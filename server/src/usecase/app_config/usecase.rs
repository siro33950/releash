use std::sync::Arc;

use crate::domain::app_config::repository::AppConfigRepository;
use crate::domain::app_config::value_objects::WorkflowConfig;
use crate::domain::app_config::AppConfig;
use crate::usecase::app_config::error::UsecaseError;
use crate::usecase::state_subscription::StateChangeSource;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkflowConfigInput {
    pub approval_auto_approve: bool,
}

/// アプリ全体の設定の取得と変更を受け付ける。
pub struct AppConfigUsecase {
    config_mutation: Arc<parking_lot::Mutex<()>>,
    repository: Arc<dyn AppConfigRepository>,
    state_publisher: Option<crate::usecase::state_subscription::StateSubscriptionUsecase>,
}

impl AppConfigUsecase {
    /// 設定の保存先と変更時の排他を受け取る。
    pub fn new(
        repository: Arc<dyn AppConfigRepository>,
        config_mutation: Arc<parking_lot::Mutex<()>>,
    ) -> Self {
        Self {
            config_mutation,
            repository,
            state_publisher: None,
        }
    }

    pub fn with_state_publisher(
        mut self,
        publisher: crate::usecase::state_subscription::StateSubscriptionUsecase,
    ) -> Self {
        self.state_publisher = Some(publisher);
        self
    }

    /// desktop の設定を含む、保存済みのアプリ全体の設定を返す。
    pub(crate) fn desktop_settings(&self) -> Result<AppConfig, UsecaseError> {
        Ok(self.repository.load()?)
    }

    /// 保存済みの workflow の承認方針を返す。
    pub fn get_workflow_config(&self) -> Result<WorkflowConfig, UsecaseError> {
        let config = self.repository.load()?;
        Ok(config.workflow().clone())
    }

    /// 保存済みの Terminal の起動コマンドを返す。
    pub fn terminal_startup_command(&self) -> Result<String, UsecaseError> {
        let config = self.repository.load()?;
        Ok(config.terminal_startup_command().to_owned())
    }

    /// 登録した Repository `repo_path` の信用を返す。登録していない path では失敗する。
    pub fn repository_trust(
        &self,
        repo_path: &str,
    ) -> Result<crate::domain::workflow::RepositoryTrust, UsecaseError> {
        Ok(self.repository.load()?.repository_trust(repo_path)?)
    }

    /// 登録した Repository `repo_path` の層の定義と PromptFile を信用するかの、利用者の決定を保存する。
    ///
    /// `trusted` が偽の決定は、確認を断ったときと、信用を取り消したときである。
    /// 保存した後に、定義と PromptFile の変化（`StateChangeSource::WorkflowDefinitions`）を知らせる。
    /// その Repository の worktree を対象にした一覧、詳細、診断、起動メニュー、層の扱いと、Repository の信用を、
    /// 購読している画面に届け直すためである。始まっている実行には触れない。
    /// 登録していない path では、何も保存せず、知らせずに失敗する。
    pub fn decide_repository_trust(
        &self,
        repo_path: &str,
        trusted: bool,
    ) -> Result<(), UsecaseError> {
        let guard = self.config_mutation.lock();
        let mut config = self.repository.load()?;
        config.decide_repository_trust(repo_path, trusted)?;
        self.repository.save(config)?;
        drop(guard);

        if let Some(publisher) = &self.state_publisher {
            publisher.notify(StateChangeSource::WorkflowDefinitions);
        }
        Ok(())
    }

    /// Terminal の起動コマンドの変更を保存する。
    pub fn update_terminal_startup_command(&self, command: String) -> Result<(), UsecaseError> {
        let guard = self.config_mutation.lock();
        let mut config = self.repository.load()?;
        config.update_terminal_startup_command(command)?;
        self.repository.save(config)?;
        drop(guard);

        if let Some(publisher) = &self.state_publisher {
            publisher.notify(StateChangeSource::AppConfig);
        }
        Ok(())
    }

    /// performance telemetry の有効・無効を保存する。
    pub fn update_performance_telemetry(&self, enabled: bool) -> Result<(), UsecaseError> {
        let guard = self.config_mutation.lock();
        let mut config = self.repository.load()?;
        config.update_performance_telemetry(enabled);
        self.repository.save(config)?;
        drop(guard);

        if let Some(publisher) = &self.state_publisher {
            publisher.notify(StateChangeSource::AppConfig);
        }
        Ok(())
    }

    /// 最小化状態で起動する設定の変更を保存する。
    pub fn update_app_settings(&self, start_minimized: bool) -> Result<(), UsecaseError> {
        let guard = self.config_mutation.lock();
        let mut config = self.repository.load()?;
        config.update_start_minimized(start_minimized);
        self.repository.save(config)?;
        drop(guard);

        if let Some(publisher) = &self.state_publisher {
            publisher.notify(StateChangeSource::AppConfig);
        }
        Ok(())
    }

    /// ログイン時に起動する設定の変更を保存する。
    pub fn update_login_item_preference(&self, requested: bool) -> Result<(), UsecaseError> {
        let guard = self.config_mutation.lock();
        let mut config = self.repository.load()?;
        config.update_auto_launch(requested);
        self.repository.save(config)?;
        drop(guard);

        if let Some(publisher) = &self.state_publisher {
            publisher.notify(StateChangeSource::AppConfig);
        }
        Ok(())
    }

    /// 承認の自動化の有効・無効を保存する。
    pub fn update_workflow_config(&self, input: WorkflowConfigInput) -> Result<(), UsecaseError> {
        let guard = self.config_mutation.lock();
        let mut config = self.repository.load()?;
        config.update_approval_auto_approve(input.approval_auto_approve);
        self.repository.save(config)?;
        drop(guard);

        if let Some(publisher) = &self.state_publisher {
            publisher.notify(StateChangeSource::AppConfig);
        }
        Ok(())
    }

    /// crash reporting の有効・無効を保存する。
    pub fn update_crash_reporting(&self, enabled: bool) -> Result<(), UsecaseError> {
        let guard = self.config_mutation.lock();
        let mut config = self.repository.load()?;
        config.update_crash_reporting(enabled);
        self.repository.save(config)?;
        drop(guard);

        if let Some(publisher) = &self.state_publisher {
            publisher.notify(StateChangeSource::AppConfig);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "usecase_test.rs"]
mod usecase_tests;
