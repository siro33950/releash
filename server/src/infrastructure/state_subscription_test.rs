use super::*;
use futures_util::FutureExt;

#[tokio::test]
async fn test_配信通知_状態を変えた操作だけ待機者を起こす() {
    // Given
    let runtime = StateSubscriptionRuntime::<u64>::new("boot".into());
    let unchanged = runtime.changed.notified();
    tokio::pin!(unchanged);
    unchanged.as_mut().enable();
    // When
    runtime.mutate(|_| ((), false));
    // Then
    assert!(unchanged.as_mut().now_or_never().is_none());

    // Given
    let changed = runtime.changed.notified();
    tokio::pin!(changed);
    changed.as_mut().enable();
    // When
    runtime
        .mutate(|state| (state.open("client".into()), true))
        .unwrap();
    // Then
    assert!(changed.as_mut().now_or_never().is_some());
}

#[tokio::test]
async fn test_配信通知_updateも状態が変わった場合だけ待機者を起こす() {
    // Given
    let runtime = StateSubscriptionRuntime::<u64>::new("boot".into());
    let unchanged = runtime.changed.notified();
    tokio::pin!(unchanged);
    unchanged.as_mut().enable();

    // When
    runtime.update(|_| Ok(false)).unwrap();

    // Then
    assert!(unchanged.as_mut().now_or_never().is_none());

    // Given
    let changed = runtime.changed.notified();
    tokio::pin!(changed);
    changed.as_mut().enable();

    // When
    runtime
        .update(|state| {
            state
                .register("target".into(), 0, Delivery::Full)
                .map(|_| true)
        })
        .unwrap();

    // Then
    assert!(changed.as_mut().now_or_never().is_some());

    let repeated = runtime.changed.notified();
    tokio::pin!(repeated);
    repeated.as_mut().enable();
    runtime
        .update(|state| state.publish("target", 0, None))
        .unwrap();
    assert!(repeated.as_mut().now_or_never().is_none());
}
fn registry() -> Subscriptions<u64> {
    let mut state = Subscriptions::new("boot".into());
    state
        .register("workspaces".into(), 0, Delivery::Full)
        .unwrap();
    state
        .register("providers".into(), 0, Delivery::Delta)
        .unwrap();
    state.open("client".into()).unwrap();
    state
}

async fn bookmark_at_tick(
    next: impl std::future::Future<Output = Option<StateSubscriptionEvent<u64>>>,
    expected: &str,
) -> Option<StateSubscriptionEvent<u64>> {
    tokio::time::timeout(std::time::Duration::from_millis(100), next)
        .await
        .unwrap_or_else(|_| panic!("{expected}を待機。仮想時間10秒経過後も次のイベントはPending"))
}

#[tokio::test(start_paused = true)]
async fn test_定期印_別対象の更新が続いても無通信の購読へ送る() {
    // Given
    let runtime = StateSubscriptionRuntime::new("boot".into());
    runtime
        .state
        .lock()
        .register("idle".into(), 0_u64, Delivery::Full)
        .unwrap();
    runtime
        .state
        .lock()
        .register("busy".into(), 0_u64, Delivery::Full)
        .unwrap();
    runtime.state.lock().open("client".into()).unwrap();
    {
        let mut state = runtime.state.lock();
        state
            .reserve("client", "idle", "idle")
            .and_then(|()| state.activate("idle"))
    }
    .unwrap();
    let mut stream = Box::pin(runtime.stream("client".into(), (), |_, _| {}));
    assert!(matches!(
        stream.next().await,
        Some(StateSubscriptionEvent::Ready)
    ));
    assert!(matches!(
        stream.next().await,
        Some(StateSubscriptionEvent::Item(_, Event::Snapshot(_, _)))
    ));
    assert!(matches!(
        stream.next().await,
        Some(StateSubscriptionEvent::Item(_, Event::Bookmark(_)))
    ));
    let waiting = stream.next();
    tokio::pin!(waiting);
    assert!(waiting.as_mut().now_or_never().is_none());
    // When
    for value in 1..=9 {
        tokio::time::advance(std::time::Duration::from_secs(1)).await;
        runtime
            .update(|state| state.publish("busy", value, None))
            .unwrap();
        assert!(
            waiting.as_mut().now_or_never().is_none(),
            "{value}秒で定期印が届いた"
        );
    }
    tokio::time::advance(std::time::Duration::from_secs(1)).await;
    // Then
    assert!(matches!(
        bookmark_at_tick(waiting, "idle の版付き定期印").await,
        Some(StateSubscriptionEvent::Item(target, Event::Bookmark(_))) if target == "idle"
    ));
}

#[tokio::test(start_paused = true)]
async fn test_定期印_snapshot待ちの購読だけでもstreamに送る() {
    // Given
    let runtime = StateSubscriptionRuntime::<u64>::new("boot".into());
    runtime.state.lock().open("client".into()).unwrap();
    runtime
        .state
        .lock()
        .register_delta(
            "waiting",
            Version {
                epoch: "boot".into(),
                sequence: 0,
            },
            100,
        )
        .unwrap();
    {
        let mut state = runtime.state.lock();
        state
            .reserve("client", "waiting", "waiting")
            .and_then(|()| state.activate("waiting"))
    }
    .unwrap();
    let mut stream = Box::pin(runtime.stream("client".into(), (), |_, _| {}));
    assert!(matches!(
        stream.next().await,
        Some(StateSubscriptionEvent::Ready)
    ));
    let waiting = stream.next();
    tokio::pin!(waiting);
    assert!(waiting.as_mut().now_or_never().is_none());
    // When
    tokio::time::advance(std::time::Duration::from_secs(10)).await;
    // Then
    assert!(matches!(
        bookmark_at_tick(waiting, "snapshot待ちのstreamの定期印").await,
        Some(StateSubscriptionEvent::Bookmark)
    ));
}

#[tokio::test(start_paused = true)]
async fn test_定期印_変更が送り待ちでもstreamへ間隔どおり送る() {
    // Given
    let runtime = StateSubscriptionRuntime::new("boot".into());
    runtime
        .state
        .lock()
        .register("target".into(), 0_u64, Delivery::Full)
        .unwrap();
    runtime.state.lock().open("client".into()).unwrap();
    {
        let mut state = runtime.state.lock();
        state
            .reserve("client", "target", "target")
            .and_then(|()| state.activate("target"))
    }
    .unwrap();
    let mut stream = Box::pin(runtime.stream("client".into(), (), |_, _| {}));
    assert!(matches!(
        stream.next().await,
        Some(StateSubscriptionEvent::Ready)
    ));
    assert!(matches!(
        stream.next().await,
        Some(StateSubscriptionEvent::Item(_, Event::Snapshot(_, _)))
    ));
    assert!(matches!(
        stream.next().await,
        Some(StateSubscriptionEvent::Item(_, Event::Bookmark(_)))
    ));
    runtime.state.lock().publish("target", 1, None).unwrap();
    // When
    tokio::time::advance(std::time::Duration::from_secs(10)).await;
    // Then
    assert!(matches!(
        bookmark_at_tick(stream.next(), "送り待ちの変更に先行するstreamの定期印").await,
        Some(StateSubscriptionEvent::Bookmark)
    ));
    assert!(matches!(
        stream.next().await,
        Some(StateSubscriptionEvent::Item(_, Event::Change(_, _, _)))
    ));
}

#[tokio::test(start_paused = true)]
async fn test_定期印_購読の無いstreamにも間隔ごとに送る() {
    // Given
    let runtime = StateSubscriptionRuntime::<u64>::new("boot".into());
    runtime.state.lock().open("client".into()).unwrap();
    let mut stream = Box::pin(runtime.stream("client".into(), (), |_, _| {}));
    assert!(matches!(
        stream.next().await,
        Some(StateSubscriptionEvent::Ready)
    ));
    let waiting = stream.next();
    tokio::pin!(waiting);
    assert!(waiting.as_mut().now_or_never().is_none());
    // When
    tokio::time::advance(std::time::Duration::from_secs(10)).await;
    // Then
    assert!(matches!(
        bookmark_at_tick(waiting, "購読のないstreamの定期印").await,
        Some(StateSubscriptionEvent::Bookmark)
    ));
}

#[test]
fn test_定期印_版付き合図を積めたか返す() {
    // Given
    let mut state = registry();
    // When / Then
    assert!(!state.bookmark("client"));
    assert!(!state.bookmark("unknown"));
    state
        .reserve("client", "workspaces", "workspaces")
        .and_then(|()| {
            state.activate("workspaces").inspect_err(|_| {
                let _ = state.stop("client", "workspaces");
            })
        })
        .unwrap();
    assert!(!state.bookmark("client"));
    state.next("client");
    state.next("client");
    assert!(state.bookmark("client"));
}

#[test]
fn test_購読_初期状態と区切りの後に変更が届く() {
    // Given
    let mut state = registry();
    // When
    state
        .reserve("client", "workspaces", "workspaces")
        .and_then(|()| {
            state.activate("workspaces").inspect_err(|_| {
                let _ = state.stop("client", "workspaces");
            })
        })
        .unwrap();
    state.publish("workspaces", 1, None).unwrap();
    // Then
    assert!(
        matches!(state.next("client"), Some((_, Event::Snapshot(Version {sequence: 0, ..}, value))) if *value == 0)
    );
    assert!(matches!(
        state.next("client"),
        Some((_, Event::Bookmark(Version { sequence: 0, .. })))
    ));
    assert!(
        matches!(state.next("client"), Some((_, Event::Change(Version {sequence: 1, ..}, Delivery::Full, value))) if *value == 1)
    );
    assert!(state.next("client").is_none());
}

#[test]
fn test_購読_重複と停止と存在しない対象() {
    // Given
    let mut state = registry();
    // When
    state
        .reserve("client", "workspaces", "workspaces")
        .and_then(|()| {
            state.activate("workspaces").inspect_err(|_| {
                let _ = state.stop("client", "workspaces");
            })
        })
        .unwrap();
    assert_eq!(
        state
            .reserve("client", "workspaces", "workspaces")
            .and_then(|()| state.activate("workspaces").inspect_err(|_| {
                let _ = state.stop("client", "workspaces");
            })),
        Err(SubscriptionError::AlreadyExists)
    );
    // Then
    assert_eq!(state.clients["client"].subscriptions.len(), 1);
    assert_eq!(
        state
            .reserve("client", "missing", "missing")
            .and_then(|()| state.activate("missing").inspect_err(|_| {
                let _ = state.stop("client", "missing");
            })),
        Err(SubscriptionError::UnknownTarget)
    );
    state.stop("client", "workspaces").unwrap();
    assert!(state.next("client").is_none());
    state.publish("workspaces", 1, None).unwrap();
    assert!(state.next("client").is_none());
    state
        .reserve("client", "providers", "providers")
        .and_then(|()| {
            state.activate("providers").inspect_err(|_| {
                let _ = state.stop("client", "providers");
            })
        })
        .unwrap();
    state.close("client");
    assert_eq!(
        state
            .reserve("client", "workspaces", "workspaces")
            .and_then(|()| state.activate("workspaces").inspect_err(|_| {
                let _ = state.stop("client", "workspaces");
            })),
        Err(SubscriptionError::StreamEnded)
    );
}

#[test]
fn test_送り待ち_溢れた購読のみ再開し他の対象は続く() {
    // Given
    let mut state = registry();
    state
        .reserve("client", "workspaces", "workspaces")
        .and_then(|()| {
            state.activate("workspaces").inspect_err(|_| {
                let _ = state.stop("client", "workspaces");
            })
        })
        .unwrap();
    state
        .reserve("client", "providers", "providers")
        .and_then(|()| {
            state.activate("providers").inspect_err(|_| {
                let _ = state.stop("client", "providers");
            })
        })
        .unwrap();
    for _ in 0..4 {
        state.next("client").unwrap();
    }
    // When
    for n in 1..=70 {
        state.publish("workspaces", n, None).unwrap();
    }
    state.publish("providers", 10, Some(2)).unwrap();
    // Then
    assert!(
        matches!(state.next("client"), Some((id, Event::Snapshot(Version {sequence:70,..}, value))) if id == "workspaces" && *value == 70)
    );
    assert!(
        matches!(state.next("client"), Some((id, Event::Change(_, Delivery::Delta, value))) if id == "providers" && *value == 2)
    );
    assert!(matches!(
        state.next("client"),
        Some((_, Event::Bookmark(Version { sequence: 70, .. })))
    ));
    state.bookmark("client");
    assert!(matches!(
        state.next("client"),
        Some((_, Event::Bookmark(_)))
    ));
}

#[test]
fn test_購読数_上限がなく版は購読し直しても戻らない() {
    // Given
    let mut state = registry();
    // When
    for n in 0..100 {
        let id = format!("branches-{n}");
        state.register(id.clone(), n, Delivery::Full).unwrap();
        state
            .reserve("client", &id, &id)
            .and_then(|()| {
                state.activate(&id).inspect_err(|_| {
                    let _ = state.stop("client", &id);
                })
            })
            .unwrap();
    }
    state.publish("workspaces", 5, None).unwrap();
    state.close("client");
    state.open("client".into()).unwrap();
    state
        .reserve("client", "workspaces", "workspaces")
        .and_then(|()| {
            state.activate("workspaces").inspect_err(|_| {
                let _ = state.stop("client", "workspaces");
            })
        })
        .unwrap();
    // Then
    assert!(matches!(
        state.next("client"),
        Some((_, Event::Snapshot(Version { sequence: 1, .. }, _)))
    ));
    assert_eq!(
        state.open("client".into()),
        Err(SubscriptionError::AlreadyExists)
    );
    assert_eq!(state.open("".into()), Err(SubscriptionError::InvalidId));
}

#[test]
fn test_共有購読_最後のclient終了時に対象がinactiveになる() {
    // Given
    let mut state = registry();
    state.open("other".into()).unwrap();
    // When
    state
        .reserve("client", "workspaces", "workspaces")
        .and_then(|()| {
            state.activate("workspaces").inspect_err(|_| {
                let _ = state.stop("client", "workspaces");
            })
        })
        .unwrap();
    state
        .reserve("other", "other-workspaces", "workspaces")
        .and_then(|()| {
            state.activate("other-workspaces").inspect_err(|_| {
                let _ = state.stop("other", "other-workspaces");
            })
        })
        .unwrap();
    state.stop("client", "workspaces").unwrap();
    // Then
    assert!(state.active_targets().contains("workspaces"));
    state.close("other");
    assert!(!state.active_targets().contains("workspaces"));
}

#[test]
fn test_購読開始_切断で解放したsnapshotは再取得前に再開しない() {
    let mut state = registry();
    state
        .reserve("client", "workspaces", "workspaces")
        .and_then(|()| {
            state.activate("workspaces").inspect_err(|_| {
                let _ = state.stop("client", "workspaces");
            })
        })
        .unwrap();
    state.close("client");
    state.release_inactive_snapshots();
    state.open("next".into()).unwrap();
    assert_eq!(
        state
            .reserve("next", "workspaces", "workspaces")
            .and_then(|()| state.activate("workspaces").inspect_err(|_| {
                let _ = state.stop("next", "workspaces");
            })),
        Err(SubscriptionError::UnknownTarget)
    );
    state.publish("workspaces", 1, None).unwrap();
    state
        .reserve("next", "workspaces", "workspaces")
        .and_then(|()| {
            state.activate("workspaces").inspect_err(|_| {
                let _ = state.stop("next", "workspaces");
            })
        })
        .unwrap();
    assert!(matches!(state.next("next"), Some((_, Event::Snapshot(_, value))) if *value == 1));
}

#[test]
fn test_購読開始失敗_切断済みclientの対象を登録せず既存対象を保持する() {
    // Given
    let mut state = registry();
    state
        .register("terminal-startup-command".into(), 0, Delivery::Full)
        .unwrap();
    let target = "branches";
    // When
    state.register(target.into(), 1, Delivery::Full).unwrap();
    assert_eq!(
        state
            .reserve("closed", target, target)
            .and_then(|()| state.activate(target).inspect_err(|_| {
                let _ = state.stop("closed", target);
            })),
        Err(SubscriptionError::StreamEnded)
    );
    assert_eq!(
        state.ensure_active(target),
        Err(SubscriptionError::StreamEnded)
    );
    // Then
    assert!(!state.registered(target));
    assert!(state.registered("terminal-startup-command"));
    state.register(target.into(), 1, Delivery::Full).unwrap();
    state
        .reserve("client", target, target)
        .and_then(|()| {
            state.activate(target).inspect_err(|_| {
                let _ = state.stop("client", target);
            })
        })
        .unwrap();
    assert!(state.registered(target));
}

#[test]
fn test_一覧の配信_購読中の対象だけに更新を届けて停止できる() {
    for (raw, initial, updated) in [
        ("branch-list", "main", "develop"),
        ("providers", "codex", "claude"),
    ] {
        // Given
        let mut state = Subscriptions::new("boot".into());
        state.open("client".into()).unwrap();
        for (id, value) in [(raw, vec![initial.to_string()]), ("workspaces", vec![])] {
            state.register(id.into(), value, Delivery::Full).unwrap();
            state.reserve("client", id, id).unwrap();
            state.activate(id).unwrap();
        }
        let mut events = std::collections::HashMap::new();
        while let Some((id, event)) = state.next("client") {
            events.entry(id).or_insert_with(Vec::new).push(event);
        }
        for (id, expected) in [(raw, vec![initial]), ("workspaces", vec![])] {
            assert!(matches!(events[id].as_slice(),
                [Event::Snapshot(_, value), Event::Bookmark(_)] if **value == expected));
        }
        // When
        state
            .publish(raw, vec![initial.to_string(), updated.to_string()], None)
            .unwrap();
        // Then
        assert!(
            matches!(state.next("client"), Some((id, Event::Change(version, Delivery::Full, value))) if id == raw && version.sequence == 1 && *value == [initial,updated])
        );
        assert!(state.next("client").is_none());
        state.stop("client", raw).unwrap();
        assert!(!state.active_targets().contains(raw));
        assert!(state.active_targets().contains("workspaces"));
    }
}

#[test]
fn test_複数対象の配信_指定した対象だけに変更値を届ける() {
    // Given
    let targets = [
        "branch-base",
        "branch-status",
        "current-branch",
        "worktrees",
        "repository-root",
    ];
    let mut state = Subscriptions::new("boot".into());
    state.open("client".into()).unwrap();
    for raw in targets {
        state
            .register(raw.into(), "before", Delivery::Full)
            .unwrap();
        state.reserve("client", raw, raw).unwrap();
        state.activate(raw).unwrap();
        assert!(
            matches!(state.next("client"), Some((id, Event::Snapshot(_, value))) if id == raw && *value == "before")
        );
        assert!(matches!(state.next("client"), Some((id, Event::Bookmark(_))) if id == raw));
    }
    for raw in targets {
        // When
        state.publish(raw, "after", None).unwrap();
        // Then
        assert!(
            matches!(state.next("client"), Some((id, Event::Change(version, Delivery::Full, value))) if id == raw && version.sequence == 1 && *value == "after")
        );
        assert!(state.next("client").is_none());
    }
}

#[test]
fn test_差分対象_最後のclient切断後もruntimeの登録を保持する() {
    let mut state = registry();
    let target = "terminal:3:pty";
    let version = Version {
        epoch: "runtime-1".into(),
        sequence: 0,
    };
    state.register_delta(target, version.clone(), 100).unwrap();
    state.set_delta_snapshot(target, version, 0).unwrap();
    state
        .reserve("client", target, target)
        .and_then(|()| {
            state.activate(target).inspect_err(|_| {
                let _ = state.stop("client", target);
            })
        })
        .unwrap();

    state.close("client");

    assert_eq!(
        state.ensure_active(target),
        Err(SubscriptionError::StreamEnded)
    );
    assert!(state.registered(target));
}

#[test]
fn test_購読開始確認_切断後は対象の鍵を解放し他の購読を保持する() {
    // Given
    let mut state = registry();
    state
        .register("terminal-startup-command".into(), 0, Delivery::Full)
        .unwrap();
    state.open("other".into()).unwrap();
    state
        .reserve("other", "providers", "providers")
        .and_then(|()| {
            state.activate("providers").inspect_err(|_| {
                let _ = state.stop("other", "providers");
            })
        })
        .unwrap();
    state
        .reserve("client", "workspaces", "workspaces")
        .and_then(|()| {
            state.activate("workspaces").inspect_err(|_| {
                let _ = state.stop("client", "workspaces");
            })
        })
        .unwrap();
    // When
    state.close("client");
    state.release_inactive_snapshots();
    // Then
    assert_eq!(
        state.ensure_active("workspaces"),
        Err(SubscriptionError::StreamEnded)
    );
    assert!(!state.registered("workspaces"));
    assert_eq!(state.ensure_active("providers"), Ok(()));
    assert_eq!(
        state.ensure_active("terminal-startup-command"),
        Err(SubscriptionError::StreamEnded)
    );
    assert!(!state.registered("terminal-startup-command"));
}

#[test]
fn test_開始失敗で解放した対象_再登録時は以前の版を再利用せずsnapshotを届ける() {
    // Given
    let mut state = registry();
    state
        .reserve("client", "workspaces", "workspaces")
        .and_then(|()| {
            state.activate("workspaces").inspect_err(|_| {
                let _ = state.stop("client", "workspaces");
            })
        })
        .unwrap();
    let (_, initial) = state.next("client").unwrap();
    let version = initial.version().clone();
    state.close("client");
    state.release_inactive_snapshots();
    // When
    state.publish("workspaces", 1, None).unwrap();
    assert_eq!(
        state
            .reserve("closed", "workspaces", "workspaces")
            .and_then(|()| state.activate("workspaces").inspect_err(|_| {
                let _ = state.stop("closed", "workspaces");
            })),
        Err(SubscriptionError::StreamEnded)
    );
    assert_eq!(
        state.ensure_active("workspaces"),
        Err(SubscriptionError::StreamEnded)
    );
    assert!(!state.registered("workspaces"));
    state.open("next".into()).unwrap();
    state
        .register("workspaces".into(), 2, Delivery::Full)
        .unwrap();
    state
        .reserve("next", "workspaces", "workspaces")
        .and_then(|()| {
            state.activate("workspaces").inspect_err(|_| {
                let _ = state.stop("next", "workspaces");
            })
        })
        .unwrap();
    // Then
    assert!(
        matches!(state.next("next"), Some((_, Event::Snapshot(next, value))) if next.epoch != version.epoch && *value == 2)
    );
}

#[test]
fn test_対象の解放_世代番号が尽きたら版を再利用せずエラーにする() {
    // Given
    let mut state = registry();
    state.target_generation = u64::MAX;
    // When / Then
    assert_eq!(
        state.ensure_active("workspaces"),
        Err(SubscriptionError::VersionExhausted)
    );
    assert!(state.registered("workspaces"));
}

#[test]
fn test_terminal開始_登録後の出力でsnapshotが消えても現在状態を待つ() {
    // Given
    let mut state = Subscriptions::new("boot".into());
    let target = "terminal:3:pty";
    let initial = Version {
        epoch: "runtime".into(),
        sequence: 0,
    };
    let current = Version {
        sequence: 1,
        ..initial.clone()
    };
    state.open("client".into()).unwrap();
    state.register_delta(target, initial.clone(), 100).unwrap();
    state.set_delta_snapshot(target, initial, 0).unwrap();
    state
        .publish_delta(target, current.clone(), 1, 1, true)
        .unwrap();

    // When
    state
        .reserve("client", target, target)
        .and_then(|()| {
            state.activate(target).inspect_err(|_| {
                let _ = state.stop("client", target);
            })
        })
        .unwrap();

    // Then
    assert_eq!(state.snapshot_requests("client"), vec![target]);
    assert!(state.next("client").is_none());
    state
        .set_delta_snapshot(target, current.clone(), 2)
        .unwrap();
    assert!(matches!(
        state.next("client"),
        Some((_, Event::Snapshot(version, value))) if version == current && *value == 2
    ));
}

#[test]
fn test_terminal開始_snapshot未確定の差分対象を登録してから作り直す() {
    // Given
    let mut state = registry();
    let target = "terminal:3:pty";
    let version = Version {
        epoch: "runtime".into(),
        sequence: 0,
    };
    state.register_delta(target, version.clone(), 100).unwrap();
    // When
    state
        .reserve("client", target, target)
        .and_then(|()| {
            state.activate(target).inspect_err(|_| {
                let _ = state.stop("client", target);
            })
        })
        .unwrap();
    // Then
    assert_eq!(state.snapshot_requests("client"), vec![target]);
    assert!(state.next("client").is_none());
    state
        .set_delta_snapshot(target, version.clone(), 7)
        .unwrap();
    assert!(
        matches!(state.next("client"), Some((_, Event::Snapshot(v, value))) if v == version && *value == 7)
    );
}

#[tokio::test(start_paused = true)]
async fn test_定期印_変更の配信で周期の起点をずらさない() {
    // Given
    let runtime = StateSubscriptionRuntime::new("boot".into());
    runtime
        .state
        .lock()
        .register("target".into(), 0_u64, Delivery::Full)
        .unwrap();
    runtime.state.lock().open("client".into()).unwrap();
    {
        let mut state = runtime.state.lock();
        state
            .reserve("client", "target", "target")
            .and_then(|()| state.activate("target"))
    }
    .unwrap();
    let mut stream = Box::pin(runtime.stream("client".into(), (), |_, _| {}));
    stream.next().await;
    stream.next().await;
    stream.next().await;
    // When
    tokio::time::advance(std::time::Duration::from_secs(9)).await;
    runtime
        .update(|state| state.publish("target", 1, None))
        .unwrap();
    assert!(matches!(
        stream.next().await,
        Some(StateSubscriptionEvent::Item(_, Event::Change(_, _, _)))
    ));
    tokio::time::advance(std::time::Duration::from_secs(1)).await;
    // Then
    assert!(matches!(
        bookmark_at_tick(stream.next(), "変更を配信したtargetの版付き定期印").await,
        Some(StateSubscriptionEvent::Item(_, Event::Bookmark(_)))
    ));
    assert!(stream.next().now_or_never().is_none());
}

#[test]
fn test_差分購読_零単位の要素も一単位として数える() {
    // Given
    let mut state = registry();
    let target = "terminal:3:pty";
    let version = Version {
        epoch: "runtime-1".into(),
        sequence: 0,
    };
    state.register_delta(target, version.clone(), 100).unwrap();
    state
        .set_delta_snapshot(target, version.clone(), 0)
        .unwrap();
    state
        .reserve("client", target, target)
        .and_then(|()| {
            state.activate(target).inspect_err(|_| {
                let _ = state.stop("client", target);
            })
        })
        .unwrap();
    state.next("client");
    state.next("client");

    // When
    state
        .publish_delta(target, version.clone(), 1, 0, false)
        .unwrap();
    state
        .publish_delta(
            target,
            Version {
                sequence: 1,
                ..version
            },
            2,
            4,
            true,
        )
        .unwrap();

    // Then
    assert_eq!(state.pending_amount("client", target), 5);
    state.next("client");
    assert_eq!(state.pending_amount("client", target), 4);
    state.next("client");
    assert_eq!(state.pending_amount("client", target), 0);
}

#[test]
fn test_差分購読_量の超過と作り直しは現在状態を要求する() {
    // Given
    let mut state = registry();
    let target = "terminal:3:pty";
    let version = Version {
        epoch: "runtime-1".into(),
        sequence: 10,
    };
    state.register_delta(target, version.clone(), 100).unwrap();
    state
        .set_delta_snapshot(target, version.clone(), 0)
        .unwrap();
    state
        .reserve("client", target, target)
        .and_then(|()| {
            state.activate(target).inspect_err(|_| {
                let _ = state.stop("client", target);
            })
        })
        .unwrap();
    state.next("client");
    state.next("client");
    // When
    for sequence in 11..=80 {
        state
            .publish_delta(
                target,
                Version {
                    sequence,
                    ..version.clone()
                },
                sequence,
                2,
                true,
            )
            .unwrap();
        if sequence == 60 {
            assert_eq!(state.pending_amount("client", target), 100);
            assert!(state.snapshot_requests("client").is_empty());
        }
        if sequence == 61 {
            assert_eq!(state.pending_amount("client", target), 0);
            assert_eq!(state.snapshot_requests("client"), vec![target]);
        }
    }
    // Then
    assert_eq!(state.snapshot_requests("client"), vec![target]);
    assert!(state.next("client").is_none());
    state
        .register_delta(
            target,
            Version {
                epoch: "runtime-2".into(),
                sequence: 10,
            },
            100,
        )
        .unwrap();
    assert!(state.needs_snapshot(target, Some(&version)).unwrap());
}

#[test]
fn test_差分再開_同番号の変更の履歴が欠けたら現在状態を要求する() {
    // Given
    let mut state = registry();
    let target = "terminal:3:pty";
    let version = Version {
        epoch: "runtime".into(),
        sequence: 0,
    };
    state
        .register_delta(target, version.clone(), 100_000)
        .unwrap();
    // When
    for value in 0..=RETAINED_CHANGES {
        if value == RETAINED_CHANGES {
            assert!(!state.needs_snapshot(target, Some(&version)).unwrap());
        }
        state
            .publish_delta(target, version.clone(), value as u64, 0, false)
            .unwrap();
    }
    // Then
    assert!(state.needs_snapshot(target, Some(&version)).unwrap());
}

#[test]
fn test_差分購読_出力欠落後の同番号変更だけで再開せずsnapshotを要求する() {
    // Given
    let mut state = registry();
    let target = "terminal:3:pty";
    let version = |sequence| Version {
        epoch: "runtime".into(),
        sequence,
    };
    state.register_delta(target, version(0), 100_000).unwrap();
    state.set_delta_snapshot(target, version(0), 0).unwrap();
    state
        .reserve("client", target, target)
        .and_then(|()| {
            state.activate(target).inspect_err(|_| {
                let _ = state.stop("client", target);
            })
        })
        .unwrap();
    state.next("client");
    state.next("client");
    // When
    state
        .publish_delta(target, version(1), 20, 0, false)
        .unwrap();
    // Then
    assert_eq!(state.snapshot_requests("client"), vec![target]);
    assert!(state.next("client").is_none());
    assert!(state.needs_snapshot(target, Some(&version(0))).unwrap());
}

#[test]
fn test_差分復元要求_同じ対象の全購読を現在状態から再開する() {
    // Given
    let mut state = registry();
    let target = "terminal:3:pty";
    let version = Version {
        epoch: "runtime".into(),
        sequence: 1,
    };
    state
        .register_delta(target, version.clone(), 100_000)
        .unwrap();
    state
        .set_delta_snapshot(target, version.clone(), 10)
        .unwrap();
    state.open("second".into()).unwrap();
    for client in ["client", "second"] {
        state
            .reserve(client, client, target)
            .and_then(|()| {
                state.activate(client).inspect_err(|_| {
                    let _ = state.stop(client, client);
                })
            })
            .unwrap();
        state.next(client);
        state.next(client);
    }
    // When
    assert!(state.require_delta_snapshot(target).unwrap());
    // Then
    for client in ["client", "second"] {
        assert_eq!(state.snapshot_requests(client), vec![target]);
        assert!(state.next(client).is_none());
    }
    let mut clients = state.snapshot_request_clients(target);
    clients.sort();
    assert_eq!(clients, ["client", "second"]);
    assert!(!state.require_delta_snapshot(target).unwrap());
    assert_eq!(state.snapshot_request_clients(target).len(), 2);
    state
        .set_delta_snapshot(target, version.clone(), 20)
        .unwrap();
    for client in ["client", "second"] {
        assert!(
            matches!(state.next(client), Some((_, Event::Snapshot(v, value))) if v == version && *value == 20)
        );
    }
}

#[test]
fn test_購読対象削除_差分履歴を解放し購読は明示停止まで保つ() {
    // Given
    let target = "terminal:5:/repo";
    let mut state = Subscriptions::new("boot".into());
    let version = Version {
        epoch: "runtime-1".into(),
        sequence: 0,
    };
    state
        .register_delta(target, version.clone(), 100_000)
        .unwrap();
    state
        .set_delta_snapshot(target, version.clone(), "snapshot")
        .unwrap();
    state.open("client".into()).unwrap();
    state
        .reserve("client", target, target)
        .and_then(|()| {
            state.activate(target).inspect_err(|_| {
                let _ = state.stop("client", target);
            })
        })
        .unwrap();
    state
        .publish_delta(
            target,
            Version {
                sequence: 1,
                ..version.clone()
            },
            "output",
            6,
            true,
        )
        .unwrap();
    // When
    state.unregister(target).unwrap();
    // Then
    assert!(state.targets.is_empty());
    state.bookmark("client");
    assert!(state.snapshot_requests("client").is_empty());
    assert!(matches!(
        state.next("client"),
        Some((_, Event::Snapshot(_, _)))
    ));
    assert!(matches!(
        state.next("client"),
        Some((_, Event::Bookmark(_)))
    ));
    assert!(
        matches!(state.next("client"), Some((_, Event::Change(_, Delivery::Delta, value))) if *value == "output")
    );
    assert!(state
        .lookup(target)
        .is_some_and(|(client, actual_target)| client == "client" && actual_target == target));
    assert!(state.next("client").is_none());
    state
        .register_delta(
            target,
            Version {
                epoch: "runtime-2".into(),
                sequence: 0,
            },
            100_000,
        )
        .unwrap();
    assert!(state.needs_snapshot(target, Some(&version)).unwrap());
}

#[test]
fn test_購読対象再作成_送り待ちが無い購読と溢れた購読も再開する() {
    for overflow in [false, true] {
        // Given
        let mut state = registry();
        let target = "terminal:3:pty";
        let version = Version {
            epoch: "runtime".into(),
            sequence: 0,
        };
        state.register_delta(target, version.clone(), 1).unwrap();
        state
            .set_delta_snapshot(target, version.clone(), 0)
            .unwrap();
        state
            .reserve("client", target, target)
            .and_then(|()| {
                state.activate(target).inspect_err(|_| {
                    let _ = state.stop("client", target);
                })
            })
            .unwrap();
        state.next("client");
        state.next("client");
        if overflow {
            state
                .publish_delta(
                    target,
                    Version {
                        sequence: 1,
                        ..version
                    },
                    1,
                    2,
                    true,
                )
                .unwrap();
        }
        // When
        state.unregister(target).unwrap();
        // Then
        assert!(!state.registered(target));
        assert!(state
            .lookup(target)
            .is_some_and(|(client, actual_target)| client == "client" && actual_target == target));
        assert!(state.next("client").is_none());
        let new = Version {
            epoch: "new".into(),
            sequence: 0,
        };
        state.register_delta(target, new.clone(), 100).unwrap();
        assert_eq!(state.snapshot_requests("client"), vec![target]);
        state.set_delta_snapshot(target, new.clone(), 2).unwrap();
        assert_eq!(
            state.next("client"),
            Some((target.into(), Event::Snapshot(new.clone(), Arc::new(2))))
        );
        assert_eq!(
            state.next("client"),
            Some((target.into(), Event::Bookmark(new.clone())))
        );
        let output = Version { sequence: 1, ..new };
        state
            .publish_delta(target, output.clone(), 3, 1, true)
            .unwrap();
        assert_eq!(
            state.next("client"),
            Some((
                target.into(),
                Event::Change(output, Delivery::Delta, Arc::new(3))
            ))
        );
        state.stop("client", target).unwrap();
        assert!(!state
            .lookup(target)
            .is_some_and(|(client, actual_target)| client == "client" && actual_target == target));
        assert!(state.clients["client"].order.is_empty());
    }
}

#[test]
fn test_差分対象再作成_旧世代の送り待ちを新世代snapshotより先に届ける() {
    // Given
    let mut state = registry();
    let target = "terminal:3:pty";
    let old = Version {
        epoch: "old".into(),
        sequence: 0,
    };
    let new = Version {
        epoch: "new".into(),
        sequence: 1,
    };
    state.register_delta(target, old.clone(), 100).unwrap();
    state.set_delta_snapshot(target, old.clone(), 0).unwrap();
    state
        .reserve("client", target, target)
        .and_then(|()| {
            state.activate(target).inspect_err(|_| {
                let _ = state.stop("client", target);
            })
        })
        .unwrap();
    state.next("client");
    state.next("client");
    state
        .publish_delta(target, old.clone(), 7, 0, false)
        .unwrap();
    // When
    state.unregister(target).unwrap();
    state
        .register_delta(
            target,
            Version {
                sequence: 0,
                ..new.clone()
            },
            100,
        )
        .unwrap();
    state
        .publish_delta(target, new.clone(), 8, 101, true)
        .unwrap();
    state.set_delta_snapshot(target, new.clone(), 9).unwrap();
    // Then
    assert_eq!(
        state.next("client"),
        Some((
            target.into(),
            Event::Change(old, Delivery::Delta, Arc::new(7))
        ))
    );
    assert_eq!(
        state.next("client"),
        Some((target.into(), Event::Snapshot(new.clone(), Arc::new(9))))
    );
    assert_eq!(
        state.next("client"),
        Some((target.into(), Event::Bookmark(new)))
    );
    assert!(state
        .lookup(target)
        .is_some_and(|(client, actual_target)| client == "client" && actual_target == target));
    state.stop("client", target).unwrap();
    assert!(!state
        .lookup(target)
        .is_some_and(|(client, actual_target)| client == "client" && actual_target == target));
}

#[test]
fn test_差分の番号判定_重複を捨て同版を積み古い非更新で復元を要求する() {
    // Given
    let mut state = Subscriptions::new("boot".into());
    let version = Version {
        epoch: "epoch".into(),
        sequence: 4,
    };
    state.register_delta("delta", version.clone(), 100).unwrap();
    state
        .set_delta_snapshot("delta", version.clone(), 0)
        .unwrap();
    state.open("client".into()).unwrap();
    state
        .reserve("client", "delta", "delta")
        .and_then(|()| {
            state.activate("delta").inspect_err(|_| {
                let _ = state.stop("client", "delta");
            })
        })
        .unwrap();
    // When / Then
    for sequence in [3, 4] {
        assert_eq!(
            state.apply_delta("delta", sequence, 1, 1, true),
            Ok(DeltaPublication::Discarded)
        );
        assert_eq!(state.current_version("delta"), Some(version.clone()));
    }
    assert_eq!(
        state.apply_delta("delta", 4, 2, 0, false),
        Ok(DeltaPublication::Published)
    );
    assert_eq!(
        state.apply_delta("delta", 3, 3, 0, false),
        Ok(DeltaPublication::SnapshotRequired(true))
    );
    assert_eq!(
        state.apply_delta("delta", 3, 3, 0, false),
        Ok(DeltaPublication::SnapshotRequired(false))
    );
    assert_eq!(state.snapshot_requests("client"), vec!["delta"]);
    assert_eq!(
        state.apply_delta("delta", 5, 4, 1, true),
        Ok(DeltaPublication::Published)
    );
    assert_eq!(state.current_version("delta").unwrap().sequence, 5);
    assert_eq!(
        state.apply_delta("absent", 5, 5, 1, true),
        Ok(DeltaPublication::Discarded)
    );
}

#[test]
fn test_対象単位の停止_他の開始途中の状態を保持する() {
    // Given
    let mut state = Subscriptions::new("boot".into());
    state
        .register("starting".into(), 10, Delivery::Full)
        .unwrap();
    let version = Version {
        epoch: "epoch".into(),
        sequence: 0,
    };
    state.register_delta("delta", version.clone(), 100).unwrap();
    state.set_delta_snapshot("delta", version, 0).unwrap();
    state.open("client".into()).unwrap();
    state
        .reserve("client", "delta", "delta")
        .and_then(|()| {
            state.activate("delta").inspect_err(|_| {
                let _ = state.stop("client", "delta");
            })
        })
        .unwrap();
    state.apply_delta("delta", 1, 1, 1, true).unwrap();
    let version = state.current_version("delta").unwrap();
    state
        .set_delta_snapshot("delta", version.clone(), 1)
        .unwrap();
    // When
    assert!(state.stop("client", "delta").unwrap());
    assert!(state
        .release_inactive_snapshots_except(&std::collections::HashSet::from(["starting".into()])));
    assert_eq!(state.snapshot("delta"), None);
    // Then
    assert!(state
        .reserve("client", "starting", "starting")
        .and_then(|()| state.activate("starting").inspect_err(|_| {
            let _ = state.stop("client", "starting");
        }))
        .is_ok());
    assert!(
        matches!(state.next("client"), Some((target, Event::Snapshot(_, _))) if target == "starting")
    );
}

#[tokio::test]
async fn test_版指定の登録解除_一致時だけ通知して購読者の有無を返す() {
    for (registered, epoch, subscribed, result_expected, notified, retained) in [
        (false, "current", false, false, false, false),
        (true, "old", true, false, false, true),
        (true, "current", true, true, true, false),
        (true, "current", false, false, true, false),
    ] {
        // Given
        let runtime = StateSubscriptionRuntime::<u64>::new("boot".into());
        runtime
            .update(|state| {
                if registered {
                    state.register_delta(
                        "target",
                        Version {
                            epoch: "current".into(),
                            sequence: 0,
                        },
                        100,
                    )?;
                    if subscribed {
                        state.open("client".into())?;
                        state.reserve("client", "target", "target").and_then(|()| {
                            state.activate("target").inspect_err(|_| {
                                let _ = state.stop("client", "target");
                            })
                        })?;
                    }
                }
                Ok(true)
            })
            .unwrap();
        let changed = runtime.changed.notified();
        tokio::pin!(changed);
        changed.as_mut().enable();
        // When
        let result = runtime.mutate(|state| state.unregister_epoch("target", epoch));
        // Then
        assert_eq!(result, result_expected);
        assert_eq!(changed.as_mut().now_or_never().is_some(), notified);
        assert_eq!(
            runtime.inspect(|state| state.registered("target")),
            retained
        );
    }
}

#[test]
fn test_購読識別子_全clientで重複を拒み停止と切断後は再利用できる() {
    // Given
    let mut state = registry();
    state.open("other".into()).unwrap();
    state
        .reserve("client", "x", "workspaces")
        .and_then(|()| {
            state.activate("x").inspect_err(|_| {
                let _ = state.stop("client", "x");
            })
        })
        .unwrap();
    state
        .reserve("client", "y", "workspaces")
        .and_then(|()| {
            state.activate("y").inspect_err(|_| {
                let _ = state.stop("client", "y");
            })
        })
        .unwrap();
    // When / Then
    for client in ["client", "other"] {
        assert_eq!(
            state.reserve(client, "x", "providers"),
            Err(SubscriptionError::AlreadyExists)
        );
    }
    assert_eq!(
        state.lookup("x"),
        Some(("client".into(), "workspaces".into()))
    );
    let mut initial = [0, 1].map(|_| {
        let (id, event) = state.next("client").unwrap();
        assert!(matches!(event, Event::Snapshot(_, _)));
        id
    });
    initial.sort();
    assert_eq!(initial, ["x", "y"]);
    state.stop("client", "x").unwrap();
    state.next("client");
    state.publish("workspaces", 1, None).unwrap();
    assert!(
        matches!(state.next("client"), Some((id, Event::Change(_, _, value))) if id == "y" && *value == 1)
    );
    assert!(!state.stop("missing", "never-started").unwrap());
    state
        .reserve("other", "x", "providers")
        .and_then(|()| {
            state.activate("x").inspect_err(|_| {
                let _ = state.stop("other", "x");
            })
        })
        .unwrap();
    state.close("other");
    state
        .reserve("client", "x", "providers")
        .and_then(|()| {
            state.activate("x").inspect_err(|_| {
                let _ = state.stop("client", "x");
            })
        })
        .unwrap();
}

#[test]
fn test_購読識別子_同時の予約は一つだけ受理する() {
    // Given
    let runtime = StateSubscriptionRuntime::<u64>::new("boot".into());
    runtime
        .update(|state| {
            state.open("a".into())?;
            state.open("b".into())?;
            Ok(false)
        })
        .unwrap();
    let barrier = Arc::new(std::sync::Barrier::new(2));
    // When
    let results = std::thread::scope(|scope| {
        let threads: Vec<_> = ["a", "b"]
            .into_iter()
            .map(|client| {
                let runtime = runtime.clone();
                let barrier = barrier.clone();
                scope.spawn(move || {
                    barrier.wait();
                    runtime.update(|state| state.reserve(client, "x", "target").map(|_| false))
                })
            })
            .collect();
        threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect::<Vec<_>>()
    });
    // Then
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    assert_eq!(
        results
            .iter()
            .filter(|result| **result == Err(SubscriptionError::AlreadyExists))
            .count(),
        1
    );
}

#[test]
fn test_差分配信_同じclientの二つの識別子へ送り片方の停止後も続ける() {
    // Given
    let mut state = registry();
    let version = Version {
        epoch: "terminal".into(),
        sequence: 0,
    };
    state
        .register_delta("terminal", version.clone(), 100)
        .unwrap();
    state
        .set_delta_snapshot("terminal", version.clone(), 0)
        .unwrap();
    for id in ["x", "y"] {
        state
            .reserve("client", id, "terminal")
            .and_then(|()| {
                state.activate(id).inspect_err(|_| {
                    let _ = state.stop("client", id);
                })
            })
            .unwrap();
    }
    for _ in 0..4 {
        state.next("client").unwrap();
    }
    // When
    state
        .publish_delta(
            "terminal",
            Version {
                sequence: 1,
                ..version.clone()
            },
            1,
            5,
            true,
        )
        .unwrap();
    // Then
    let mut delivered = [0, 1].map(|_| {
        let (id, event) = state.next("client").unwrap();
        assert!(matches!(event, Event::Change(_, Delivery::Delta,value) if *value == 1));
        id
    });
    delivered.sort();
    assert_eq!(delivered, ["x", "y"]);
    assert!(state.stop("client", "x").unwrap());
    state.release_inactive_snapshots_except(&std::collections::HashSet::new());
    state
        .publish_delta(
            "terminal",
            Version {
                sequence: 2,
                ..version
            },
            2,
            5,
            true,
        )
        .unwrap();
    assert!(
        matches!(state.next("client"), Some((id, Event::Change(_, Delivery::Delta, value))) if id == "y" && *value == 2)
    );
    assert_eq!(state.pending_amount("client", "y"), 0);
    assert!(state.has_subscribers("terminal"));
}
