use crate::sidecar::SidecarRunner;
use nio_api::{AppState, SessionAction, SessionActions};
use nio_auth::{checked, signed_in, AccountResult};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub struct DaemonActions {
    pub runner: SidecarRunner,
    pub cancel: Arc<AtomicBool>,
}

impl DaemonActions {
    pub fn new(runner: SidecarRunner) -> Self {
        Self {
            runner,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl SessionActions for DaemonActions {
    fn dispatch(
        &self,
        state: Arc<AppState>,
        action: SessionAction,
    ) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        let runner = self.runner.clone();
        let cancel = self.cancel.clone();
        cancel.store(false, Ordering::SeqCst);
        Box::pin(async move {
            let _ = tokio::task::spawn_blocking(move || {
                execute_action(&state, action, &runner, cancel);
            })
            .await;
        })
    }

    fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

fn finish(state: &Arc<AppState>, notice: &str) {
    let mut core = state.core.lock().unwrap();
    if !notice.is_empty() {
        core.session.notice = notice.to_string();
    }
    core.session.finish_visit();
}

pub fn execute_action(
    state: &Arc<AppState>,
    action: SessionAction,
    runner: &SidecarRunner,
    cancel: Arc<AtomicBool>,
) {
    let now = now_ms();
    match action {
        SessionAction::Select(vehicle_id) => {
            let mut core = state.core.lock().unwrap();
            let Some(mut account) = core.session.account().cloned() else {
                core.session.finish_visit();
                return;
            };
            account.login.vehicle_id = Some(vehicle_id);
            let _ = core.session.persist(Some(account));
            core.session.finish_visit();
        }
        SessionAction::Login => {
            let prior = state.core.lock().unwrap().session.account().cloned();
            match runner.run_visit(None, false, cancel) {
                Ok(Some(site)) => {
                    let mut next = signed_in(&site, now);
                    if let Some(prior) = prior.as_ref() {
                        if !prior.login.user_id.is_empty()
                            && prior.login.user_id == next.login.user_id
                        {
                            next.login.vehicle_id = prior.login.vehicle_id.clone();
                        }
                    }
                    let mut core = state.core.lock().unwrap();
                    if let Err(err) = core.session.persist(Some(next)) {
                        core.session.notice = format!("无法保存会话：{err}");
                    } else {
                        core.session.restored = false;
                        core.session.notice.clear();
                    }
                    core.session.finish_visit();
                }
                Ok(None) => finish(state, ""),
                Err(message) => finish(state, &message),
            }
        }
        SessionAction::Renew | SessionAction::Verify => {
            let prior = state.core.lock().unwrap().session.account().cloned();
            let Some(prior) = prior else {
                finish(state, "");
                return;
            };
            match runner.run_visit(Some(&prior.state), true, cancel) {
                Ok(Some(site)) => {
                    let next = checked(&prior, Some(&site), now);
                    let mut core = state.core.lock().unwrap();
                    if matches!(next.result, AccountResult::Reauth) {
                        core.session.verification = None;
                    }
                    if let Err(err) = core.session.persist(Some(next)) {
                        core.session.notice = format!("无法保存会话：{err}");
                    } else {
                        core.session.notice.clear();
                    }
                    core.session.finish_visit();
                }
                Ok(None) => {
                    let mut retry = prior.clone();
                    retry.result = AccountResult::Retry;
                    retry.checked_at = Some(now);
                    retry.next_at = now + 300_000;
                    let mut core = state.core.lock().unwrap();
                    let _ = core.session.persist(Some(retry));
                    core.session.notice = "官网会话需要重新登录".to_string();
                    core.session.finish_visit();
                }
                Err(message) => {
                    let mut retry = prior.clone();
                    retry.result = AccountResult::Retry;
                    retry.checked_at = Some(now);
                    retry.next_at = now + 300_000;
                    let mut core = state.core.lock().unwrap();
                    let _ = core.session.persist(Some(retry));
                    core.session.notice = if message.is_empty() {
                        "本次检查失败，请检查网络或存储后重试".to_string()
                    } else {
                        message
                    };
                    core.session.finish_visit();
                }
            }
        }
    }
}
