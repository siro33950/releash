use std::fs;
use std::fs::OpenOptions;
use std::path::Path;
use std::path::PathBuf;
use std::process::Child;
use std::process::Command;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

use releashd::test_support::integration::platform::init_with_limits;
use releashd::test_support::integration::platform::LocalFileLogger;
use releashd::test_support::integration::platform::LocalLogWriter;
use releashd::test_support::integration::platform::ACTIVE_FILE_NAME;
use releashd::test_support::integration::platform::LOCK_FILE_NAME;
use releashd::test_support::integration::platform::LOG_DIRECTORY_NAME;
use releashd::test_support::integration::platform::MAX_FILE_COUNT;

const CHILD_TEST_NAME: &str =
    "infrastructure_local_log::test_ローカルログ_子プロセスから指定件数を書き込む";
const TEST_MAX_FILE_BYTES: u64 = 256;

fn serialized_record_with_size(size: usize) -> Vec<u8> {
    let serialize = |message: &str| {
        let mut record = serde_json::to_vec(&serde_json::json!({
            "timestamp_unix_ms": 0,
            "level": "WARN",
            "target": "local_log_test",
            "message": message,
            "process": "daemon",
        }))
        .unwrap();
        record.push(b'\n');
        record
    };
    let empty_record_size = serialize("").len();
    assert!(size >= empty_record_size);
    let record = serialize(&"x".repeat(size - empty_record_size));
    assert_eq!(record.len(), size);
    record
}

fn log_files(data_dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(data_dir.join(LOG_DIRECTORY_NAME))
        .unwrap()
        .map(Result::unwrap)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name == ACTIVE_FILE_NAME
                        || (name.starts_with("releash.") && name.ends_with(".log"))
                })
        })
        .collect();
    files.sort();
    files
}

fn assert_log_file_count_bound(data_dir: &Path) -> Vec<PathBuf> {
    let files = log_files(data_dir);
    assert!(!files.is_empty());
    assert!(files.len() <= MAX_FILE_COUNT);
    files
}

fn records(data_dir: &Path) -> Vec<serde_json::Value> {
    log_files(data_dir)
        .into_iter()
        .flat_map(|path| {
            fs::read_to_string(path)
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect::<Vec<_>>()
        })
        .collect()
}

fn writer(data_dir: &Path) -> LocalLogWriter {
    fs::create_dir_all(data_dir.join(LOG_DIRECTORY_NAME)).unwrap();
    LocalLogWriter::new(data_dir, TEST_MAX_FILE_BYTES, MAX_FILE_COUNT)
}

fn child_writer(data_dir: &Path, writer: &str, count: usize, max_file_bytes: u64) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .arg("--exact")
        .arg(CHILD_TEST_NAME)
        .arg("--ignored")
        .env("RELEASH_LOCAL_LOG_TEST_DIR", data_dir)
        .env("RELEASH_LOCAL_LOG_TEST_WRITER", writer)
        .env("RELEASH_LOCAL_LOG_TEST_COUNT", count.to_string())
        .env(
            "RELEASH_LOCAL_LOG_TEST_MAX_BYTES",
            max_file_bytes.to_string(),
        )
        .spawn()
        .unwrap()
}

#[test]
#[ignore]
pub fn test_ローカルログ_子プロセスから指定件数を書き込む() {
    // Given
    let Some(data_dir) = std::env::var_os("RELEASH_LOCAL_LOG_TEST_DIR") else {
        return;
    };
    let writer = std::env::var("RELEASH_LOCAL_LOG_TEST_WRITER").unwrap();
    let count = std::env::var("RELEASH_LOCAL_LOG_TEST_COUNT")
        .unwrap()
        .parse::<usize>()
        .unwrap();
    let max_file_bytes = std::env::var("RELEASH_LOCAL_LOG_TEST_MAX_BYTES")
        .unwrap()
        .parse::<u64>()
        .unwrap();
    // When
    init_with_limits(Path::new(&data_dir), max_file_bytes, MAX_FILE_COUNT).unwrap();

    log::info!(target: "local_log_test", "writer={writer} info must not be written");
    for index in 0..count {
        log::warn!(
            target: "local_log_test",
            "writer={writer} index={index} payload=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"
        );
    }
    log::error!(target: "local_log_test", "writer={writer} terminal error");
    // Then
    log::logger().flush();
}

#[test]
pub fn test_ローカルログ_初期化とflushだけではdata_dirを作らない() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let missing_data_dir = directory.path().join("missing");

    // When
    let logger =
        LocalFileLogger::new(&missing_data_dir, TEST_MAX_FILE_BYTES, MAX_FILE_COUNT).unwrap();
    log::Log::flush(&logger);

    // Then
    assert!(!missing_data_dir.exists());
}

#[test]
pub fn test_ローカルログ_process間lock保持中もlog呼び出しをブロックせず破棄件数を残す() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let logs_directory = directory.path().join(LOG_DIRECTORY_NAME);
    fs::create_dir_all(&logs_directory).unwrap();
    let lock = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(logs_directory.join(LOCK_FILE_NAME))
        .unwrap();
    fs2::FileExt::lock_exclusive(&lock).unwrap();
    let logger = Arc::new(
        LocalFileLogger::new_with_queue_capacity(
            directory.path(),
            1_024 * 1_024,
            MAX_FILE_COUNT,
            1,
        )
        .unwrap(),
    );
    let caller = Arc::clone(&logger);
    let (completed, completion) = mpsc::sync_channel(0);

    // When
    std::thread::spawn(move || {
        let record = log::Record::builder()
            .args(format_args!("writer lock is held"))
            .level(log::Level::Error)
            .target("local_log_test")
            .build();
        log::Log::log(caller.as_ref(), &record);
        completed.send(()).unwrap();
    });

    // Then
    completion
        .recv_timeout(Duration::from_secs(1))
        .unwrap_or_else(|error| {
            panic!(
                "expected log to return while lock held, completion={error:?}, dropped={}",
                logger.test_dropped_records()
            )
        });
    for _ in 0..10_000 {
        let record = log::Record::builder()
            .args(format_args!("queue pressure"))
            .level(log::Level::Warn)
            .target("local_log_test")
            .build();
        log::Log::log(logger.as_ref(), &record);
    }
    assert!(logger.test_dropped_records() > 0);

    fs2::FileExt::unlock(&lock).unwrap();
    log::Log::flush(logger.as_ref());
    assert!(records(directory.path()).iter().any(|record| {
        record["dropped_records_before"]
            .as_u64()
            .is_some_and(|count| count > 0)
    }));
}

#[test]
pub fn test_ローカルログ_複数processのwarningとerrorをprocess終了後も共通fileから参照できる() {
    // Given
    let directory = tempfile::tempdir().unwrap();

    // When
    for name in ["first", "second"] {
        let mut child = child_writer(directory.path(), name, 1, 1_024 * 1_024);
        assert!(child.wait().unwrap().success());
    }

    // Then
    let records = records(directory.path());
    assert_eq!(records.len(), 4);
    for record in &records {
        assert!(record["timestamp_unix_ms"].as_u64().is_some());
        assert!(matches!(record["level"].as_str(), Some("WARN" | "ERROR")));
        assert_eq!(record["target"], "local_log_test");
        assert!(record["message"].as_str().unwrap().contains("writer="));
        assert_eq!(record["process"], "daemon");
    }
    for name in ["first", "second"] {
        let writer = format!("writer={name}");
        assert!(records
            .iter()
            .any(|record| record["message"].as_str().unwrap().contains(&writer)));
    }
    assert!(!records.iter().any(|record| record["message"]
        .as_str()
        .unwrap()
        .contains("info must not")));
}

#[test]
pub fn test_ローカルログ_複数processの同時rotationでrecordを混線させず最大5fileを保持する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let mut children: Vec<_> = ["first", "second", "third"]
        .map(|name| child_writer(directory.path(), name, 80, 512))
        .into();

    // When
    for child in &mut children {
        assert!(child.wait().unwrap().success());
    }

    // Then
    let files = assert_log_file_count_bound(directory.path());
    assert!(files.len() >= MAX_FILE_COUNT - 1);
    for record in records(directory.path()) {
        assert_eq!(record["target"], "local_log_test");
        let message = record["message"].as_str().unwrap();
        assert!(message.starts_with("writer="));
        assert!(message.contains(" index=") || message.ends_with(" terminal error"));
        assert_eq!(record["process"], "daemon");
    }
}

#[test]
pub fn test_ローカルログ_空activeへ上限ちょうどのrecordを書いてrotateしない() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let writer = writer(directory.path());
    let record = serialized_record_with_size(usize::try_from(TEST_MAX_FILE_BYTES).unwrap());

    // When
    writer.append_locked(&record).unwrap();

    // Then
    let files = assert_log_file_count_bound(directory.path());
    assert_eq!(files, vec![writer.active_path()]);
    assert_eq!(fs::metadata(&files[0]).unwrap().len(), TEST_MAX_FILE_BYTES);
    assert_eq!(records(directory.path()).len(), 1);
}

#[test]
pub fn test_ローカルログ_空activeへの上限超過recordを分割せず1つのjson行として保持する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let writer = writer(directory.path());
    let record_size = usize::try_from(TEST_MAX_FILE_BYTES).unwrap() * (MAX_FILE_COUNT + 2) + 1;
    let record = serialized_record_with_size(record_size);

    // When
    writer.append_locked(&record).unwrap();

    // Then
    let files = assert_log_file_count_bound(directory.path());
    assert_eq!(files, vec![writer.generation_path(1)]);
    assert_eq!(fs::metadata(&files[0]).unwrap().len(), record_size as u64);
    assert_eq!(records(directory.path()).len(), 1);
}

#[test]
pub fn test_ローカルログ_既存record後の上限ちょうどのrecordを同じfileへ書いてからrotateする() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let writer = writer(directory.path());
    let existing_record = serialized_record_with_size(128);
    writer.append_locked(&existing_record).unwrap();
    let record = serialized_record_with_size(usize::try_from(TEST_MAX_FILE_BYTES).unwrap());

    // When
    writer.append_locked(&record).unwrap();

    // Then
    let files = assert_log_file_count_bound(directory.path());
    assert_eq!(files, vec![writer.generation_path(1)]);
    assert_eq!(
        fs::metadata(&files[0]).unwrap().len(),
        128 + TEST_MAX_FILE_BYTES
    );
    assert_eq!(records(directory.path()).len(), 2);
}

#[test]
pub fn test_ローカルログ_既存record後の上限超過recordも分割せず世代上限を守る() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let writer = writer(directory.path());
    writer
        .append_locked(&serialized_record_with_size(128))
        .unwrap();
    let record_size = usize::try_from(TEST_MAX_FILE_BYTES).unwrap() * (MAX_FILE_COUNT + 2) + 1;
    let record = serialized_record_with_size(record_size);

    // When
    writer.append_locked(&record).unwrap();

    // Then
    let files = assert_log_file_count_bound(directory.path());
    assert_eq!(files, vec![writer.generation_path(1)]);
    assert_eq!(
        fs::metadata(&files[0]).unwrap().len(),
        128 + record_size as u64
    );
    assert_eq!(records(directory.path()).len(), 2);
}
