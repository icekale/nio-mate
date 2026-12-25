use crate::fetch::{poll_vehicle, SidecarRenewer};
use crate::sidecar::SidecarRunner;
use nio_api::{AppState, SessionAction, SessionActions};
use nio_auth::{checked, signed_in, AccountResult, SavedLogin, SessionMachine};
use nio_fetch::client::{Renewer, SessionClient};
use nio_fetch::{discover_vehicles_from_payload, ReqwestTransport, CAR_LIST_URL};
use std::collections::BTreeMap;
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

struct NoRenewer;
impl Renewer for NoRenewer {
    async fn renew(&mut self, _prior: &SavedLogin) -> Option<nio_auth::WebLogin> {
        None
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
            execute_action(&state, action, &runner, cancel).await;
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

async fn run_visit_blocking(
    runner: &SidecarRunner,
    prior_state: Option<serde_json::Value>,
    renew: bool,
    cancel: Arc<AtomicBool>,
) -> Result<Option<nio_auth::SiteLogin>, String> {
    let runner = runner.clone();
    tokio::task::spawn_blocking(move || runner.run_visit(prior_state.as_ref(), renew, cancel))
        .await
        .map_err(|e| e.to_string())?
}

/// Fetches the vehicle list with the current token, selects a vehicle and persists the login.
async fn verify_and_select(state: &Arc<AppState>, selection: Option<&str>) -> Result<(), String> {
    let login = {
        let core = state.core.lock().unwrap();
        core.session.account().map(|a| a.login.clone())
    };
    let Some(login) = login else {
        return Err("请先登录蔚来账号".to_string());
    };
    let now = now_ms();
    let transport = ReqwestTransport::new()?;
    let mut machine = SessionMachine::new();
    machine.restore(Some(login.clone()), now);
    let mut client = SessionClient {
        machine: &mut machine,
        transport: &transport,
        now_ms: now,
    };
    let mut renewer = NoRenewer;
    let (response, payload) = client
        .fetch(CAR_LIST_URL, "GET", &BTreeMap::new(), None, &mut renewer)
        .await
        .map_err(|e| e.message)?;
    let payload = payload.ok_or_else(|| "未能识别车辆列表".to_string())?;
    let cars = discover_vehicles_from_payload(&payload, response.status < 400, response.status)
        .map_err(|e| e.message)?;
    let wanted = selection
        .map(str::to_string)
        .or_else(|| login.vehicle_id.clone());
    let vehicle_id = cars
        .iter()
        .find(|car| Some(&car.id) == wanted.as_ref())
        .map(|car| car.id.clone())
        .or_else(|| {
            if cars.len() == 1 {
                Some(cars[0].id.clone())
            } else {
                None
            }
        });
    {
        let mut core = state.core.lock().unwrap();
        let Some(mut account) = core.session.account().cloned() else {
            return Err("请先登录蔚来账号".to_string());
        };
        account.login.cars = cars;
        account.login.vehicle_id = vehicle_id;
        core.session.persist(Some(account))?;
    }
    Ok(())
}

pub async fn execute_action(
    state: &Arc<AppState>,
    action: SessionAction,
    runner: &SidecarRunner,
    cancel: Arc<AtomicBool>,
) {
    let now = now_ms();
    match action {
        SessionAction::Select(vehicle_id) => {
            {
                let mut core = state.core.lock().unwrap();
                let Some(mut account) = core.session.account().cloned() else {
                    core.session.finish_visit();
                    return;
                };
                account.login.vehicle_id = Some(vehicle_id);
                let _ = core.session.persist(Some(account));
            }
            let _ = verify_and_select(state, None).await;
            let mut core = state.core.lock().unwrap();
            core.session.finish_visit();
        }
        SessionAction::Login => {
            let prior = state.core.lock().unwrap().session.account().cloned();
            match run_visit_blocking(runner, None, false, cancel).await {
                Ok(Some(site)) => {
                    let mut next = signed_in(&site, now);
                    if let Some(prior) = prior.as_ref() {
                        if !prior.login.user_id.is_empty()
                            && prior.login.user_id == next.login.user_id
                        {
                            next.login.vehicle_id = prior.login.vehicle_id.clone();
                        }
                    }
                    {
                        let mut core = state.core.lock().unwrap();
                        if let Err(err) = core.session.persist(Some(next)) {
                            core.session.notice = format!("无法保存会话：{err}");
                            core.session.finish_visit();
                            return;
                        }
                        core.session.restored = false;
                        core.session.notice.clear();
                    }
                    match verify_and_select(state, None).await {
                        Ok(()) => {
                            let vehicle_id = {
                                let core = state.core.lock().unwrap();
                                core.session
                                    .account()
                                    .and_then(|a| a.login.vehicle_id.clone())
                            };
                            if let Some(vehicle_id) = vehicle_id {
                                let transport = match ReqwestTransport::new() {
                                    Ok(t) => t,
                                    Err(_) => {
                                        finish(state, "");
                                        return;
                                    }
                                };
                                let state_value = state
                                    .core
                                    .lock()
                                    .unwrap()
                                    .session
                                    .account()
                                    .map(|a| a.state.clone());
                                let mut renewer = SidecarRenewer {
                                    runner: Arc::new(runner.clone()),
                                    state: state_value,
                                    cancel: Arc::new(AtomicBool::new(false)),
                                };
                                let cfg = crate::DaemonConfig {
                                    port: 0,
                                    data_dir: state.data_dir.clone(),
                                    keys_dir: state.data_dir.clone(),
                                    web_dir: state.web_dir.clone(),
                                    web_password: String::new(),
                                    profile: String::new(),
                                    vehicle_id,
                                    sidecar: runner.clone(),
                                };
                                let _ = poll_vehicle(&cfg, state, &transport, &mut renewer).await;
                            }
                            finish(state, "");
                        }
                        Err(message) => finish(state, &message),
                    }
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
            match run_visit_blocking(runner, Some(prior.state.clone()), true, cancel).await {
                Ok(Some(site)) => {
                    let next = checked(&prior, Some(&site), now);
                    {
                        let mut core = state.core.lock().unwrap();
                        if matches!(next.result, AccountResult::Reauth) {
                            core.session.verification = None;
                        }
                        if let Err(err) = core.session.persist(Some(next)) {
                            core.session.notice = format!("无法保存会话：{err}");
                            core.session.finish_visit();
                            return;
                        }
                        core.session.notice.clear();
                    }
                    if !matches!(
                        state
                            .core
                            .lock()
                            .unwrap()
                            .session
                            .account()
                            .map(|a| a.result),
                        Some(AccountResult::Reauth)
                    ) {
                        if let Err(message) = verify_and_select(state, None).await {
                            finish(state, &message);
                            return;
                        }
                    }
                    finish(state, "");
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
