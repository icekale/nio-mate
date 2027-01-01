//! Tells the owner on the first of every month what the month before was like.

use crate::accounts::Logins;
use crate::fetch::{account_dirs, env_file_path, last_success};
use crate::persist::current_timestamp;
use crate::push::Channel;
use crate::vehicle_alerts::{enqueue_desktop_notification, About, DispatchOptions};
use crate::DaemonConfig;
use nio_api::AppState;
use nio_auth::SavedLogin;
use nio_core::{day_bounds_from_key, local_day_key, shift_month, SHANGHAI_OFFSET_MS};
use nio_store::monthly_report::MonthlyReport;
use nio_store::Store;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

const FILE: &str = "monthly-report.json";
const TAG: &str = "monthly";
const HOUR_MS: i64 = 60 * 60 * 1000;
/// Nine in the morning in China.
const SEND_AT_MS: i64 = 9 * HOUR_MS;
/// Orders are fetched once a day, so the last swaps of the month may still be missing at nine, and
/// what was paid for them is read after that. The report does not wait longer than this for them.
const ORDERS_WAIT_MS: i64 = HOUR_MS / 2;
const RETRIES: u32 = 24;

#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    /// The latest month that needs no report any more.
    told: String,
}

/// One account and where its messages go.
#[derive(Debug, Clone)]
pub struct Job {
    pub db_dir: PathBuf,
    pub account_dir: PathBuf,
    pub profile: String,
    pub vehicle_id: Option<String>,
    /// Id and name of every car.
    pub cars: Vec<(String, String)>,
    /// Named in the title when several people have a report.
    pub account: Option<String>,
    pub options: DispatchOptions,
}

/// What is kept between two looks at the clock.
#[derive(Debug, Default)]
pub struct Progress {
    waiting_since: Option<i64>,
    retry: Option<Retry>,
}

#[derive(Debug)]
struct Retry {
    report: MonthlyReport,
    channels: Vec<&'static str>,
    at: i64,
    left: u32,
}

impl Job {
    /// The report adds up these cars, so it takes the right to see each of them.
    fn about(&self) -> About {
        let cars = self.cars.iter();
        About {
            cars: cars
                .map(|(id, _)| nio_auth::vehicle_key(&self.keeper(id), id))
                .collect(),
            level: nio_auth::Level::All,
        }
    }

    /// Where the records of this car are.
    fn keeper(&self, car: &str) -> String {
        let store = Store::open_data_dir(&self.db_dir);
        let keeper = store.and_then(|store| store.keeper(&self.profile, car));
        keeper.unwrap_or_else(|_| self.profile.clone())
    }

    fn payments_missing(&self) -> bool {
        Store::open_data_dir(&self.db_dir)
            .and_then(|store| store.payments_missing(&self.profile))
            .unwrap_or(false)
    }

    fn report(&self, month: &str, now: i64) -> Result<Option<MonthlyReport>, String> {
        let store = Store::open_data_dir(&self.db_dir).map_err(|err| err.to_string())?;
        if let Some(car) = &self.vehicle_id {
            let filled = store.ensure_energy_backfilled(&self.keeper(car), car, now);
            filled.map_err(|err| err.to_string())?;
        }
        let report = store.monthly_report(
            &self.profile,
            &self.cars,
            month,
            now,
            self.options.rules.english(),
        );
        let mut report = report.map_err(|err| err.to_string())?;
        if let Some(report) = &mut report {
            report.title = crate::checkin::titled(&self.account, &report.title);
        }
        Ok(report)
    }

    /// The channels that did not take it, each with the reason.
    async fn push(
        &self,
        report: &MonthlyReport,
        wanted: impl Fn(&Channel) -> bool,
        now: i64,
    ) -> Vec<(&'static str, String)> {
        let mut failed = Vec::new();
        for channel in self.options.push.iter().filter(|channel| wanted(channel)) {
            let sent = channel.send(&report.title, &report.body, TAG, now).await;
            if let Err(err) = sent {
                eprintln!("[monthly-report] {}：{err}", channel.name());
                failed.push((channel.name(), err));
            }
        }
        failed
    }

    fn log(&self, level: &str, message: &str) {
        let car = self.vehicle_id.as_deref();
        let keeper = car.map_or(self.profile.clone(), |car| self.keeper(car));
        let (_, dir) = account_dirs(&self.db_dir, &keeper, car);
        crate::fetch_log::append(&dir, "vehicle", level, message, None);
    }
}

/// Sends the report once it is due. `orders_at` is the time of the last complete fetch of orders;
/// true asks for another one first.
pub async fn tick(job: &Job, orders_at: i64, progress: &mut Progress, now: i64) -> bool {
    if let Some(mut retry) = progress.retry.take() {
        if now < retry.at || job.options.rules.quiet_ms(now) > 0 {
            progress.retry = Some(retry);
        } else {
            let wanted = |channel: &Channel| retry.channels.contains(&channel.name());
            let failed = job.push(&retry.report, wanted, now).await;
            retry.channels = failed.into_iter().map(|(name, _)| name).collect();
            retry.at = now + HOUR_MS;
            retry.left -= 1;
            if !retry.channels.is_empty() && retry.left > 0 {
                progress.retry = Some(retry);
            }
        }
    }

    let file = job.account_dir.join(FILE);
    let write = |month: &str| {
        let bytes = serde_json::to_vec(&json!({ "told": month })).unwrap_or_default();
        nio_auth::write_private_atomic(&file, &bytes)
    };
    let current = local_day_key(now - SEND_AT_MS, SHANGHAI_OFFSET_MS);
    let current = &current[..7];
    let Some(month) = shift_month(current, -1) else {
        return false;
    };
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let Ok(saved) = serde_json::from_str::<Saved>(&text) else {
        // Right after installing or updating nobody waits for a report about a month long gone.
        let _ = write(&month);
        return false;
    };
    if saved.told >= month {
        return false;
    }
    if !job.options.rules.wants(TAG) {
        let _ = write(&month);
        return false;
    }
    if job.options.rules.quiet_ms(now) > 0 {
        return false;
    }
    let ended = day_bounds_from_key(&format!("{current}-01"), SHANGHAI_OFFSET_MS);
    let orders_missing = ended.is_some_and(|(ended, _)| orders_at < ended);
    if orders_missing || job.payments_missing() {
        let first = progress.waiting_since.is_none();
        let since = *progress.waiting_since.get_or_insert(now);
        if now - since < ORDERS_WAIT_MS {
            return first && orders_missing;
        }
    }
    progress.waiting_since = None;
    let report = match job.report(&month, now) {
        Ok(report) => report,
        Err(err) => {
            eprintln!("[monthly-report] 生成月报失败: {err}");
            return false;
        }
    };
    // Remembered first, or a full disk would repeat the report every minute.
    if write(&month).is_err() {
        return false;
    }
    let Some(report) = report else {
        return false;
    };
    if let Some(queue) = &job.options.desktop_notify_file {
        enqueue_desktop_notification(
            queue,
            &report.title,
            &report.body,
            TAG,
            Some(job.about()),
            now,
        );
    }
    let failed = job.push(&report, |_| true, now).await;
    job.log("info", &format!("提醒 · {}", report.title));
    for (name, err) in &failed {
        job.log("error", &format!("月报没有发到{name}：{err}"));
    }
    if !failed.is_empty() {
        progress.retry = Some(Retry {
            report,
            channels: failed.into_iter().map(|(name, _)| name).collect(),
            at: now + HOUR_MS,
            left: RETRIES,
        });
    }
    false
}

/// Sends this month so far, or the last one while there is nothing in this one, to try it out.
pub async fn send_now(job: &Job, now: i64) -> Result<Value, String> {
    let desktop = job.options.desktop_notify_file.as_ref();
    if desktop.is_none() && job.options.push.is_empty() {
        return Err("还没有可以推送的地方，请先填写并保存 Webhook 或 Telegram".to_string());
    }
    let month = local_day_key(now, SHANGHAI_OFFSET_MS)[..7].to_string();
    let mut report = job.report(&month, now)?;
    if let (None, Some(before)) = (&report, shift_month(&month, -1)) {
        report = job.report(&before, now)?;
    }
    let report = report.ok_or("这个月和上个月都没有可以汇总的记录")?;
    let shown = desktop.is_some_and(|queue| {
        enqueue_desktop_notification(
            queue,
            &report.title,
            &report.body,
            TAG,
            Some(job.about()),
            now,
        )
        .is_some()
    });
    let mut failed = job.push(&report, |_| true, now).await;
    let names = job.options.push.iter().map(Channel::name);
    let sent = names.filter(|name| failed.iter().all(|(known, _)| known != name));
    let sent: Vec<_> = shown
        .then_some("系统通知")
        .into_iter()
        .chain(sent)
        .collect();
    if desktop.is_some() && !shown {
        failed.push(("系统通知", "写不进数据目录，请检查磁盘空间".to_string()));
    }
    let failed: Vec<_> = failed
        .iter()
        .map(|(name, err)| json!({ "name": name, "error": err }))
        .collect();
    Ok(json!({
        "ok": true,
        "report": { "title": report.title, "body": report.body },
        "sent": sent,
        "failed": failed,
    }))
}

pub(crate) async fn run(config: DaemonConfig, state: Arc<AppState>, cancel: Arc<AtomicBool>) {
    let mut progress: BTreeMap<String, Progress> = BTreeMap::new();
    while !cancel.load(Ordering::Relaxed) {
        let logins = Logins::of(&state);
        let at_work = logins.as_ref().map(|logins| logins.job.clone());
        // One person has the same profile with every brand and gets one report.
        let mut people: Vec<SavedLogin> = Vec::new();
        let mut all = logins.map(|logins| logins.all).unwrap_or_default();
        // The NIO login of a person has the orders.
        all.sort_by_key(|login| login.brand != nio_auth::Brand::Nio);
        for login in all {
            match people.iter_mut().find(|p| p.profile == login.profile) {
                Some(person) => person.cars.extend(login.cars),
                None => people.push(login),
            }
        }
        let several = people.len() > 1;
        for login in people {
            let (profile, key) = (login.profile.clone(), login.account_key());
            let account = several.then(|| {
                let session = &state.core.lock().unwrap().session;
                let account = session.account_by_key(&key);
                account.map(|account| session.title_of(account))
            });
            let db_dir = config.data_dir.join("data");
            let env = crate::change::job_env(&env_file_path(&config));
            let mut options = DispatchOptions::from_lookup(|key| env.get(key).cloned());
            // Without a desktop shell the notice waits here for a connected Mac app.
            let notices = db_dir.join(nio_api::NOTICES_FILE);
            options.desktop_notify_file.get_or_insert(notices);
            let car = login.vehicle_id.as_deref();
            let (account_dir, car_dir) = account_dirs(&db_dir, &profile, car);
            let orders_at = match crate::change::change_configured(&env, true) {
                true => last_success(&car_dir, "last-fetch-change.json").unwrap_or(0),
                false => i64::MAX,
            };
            let cars = login.cars.into_iter().map(|car| (car.id, car.name));
            let job = Job {
                db_dir,
                account_dir,
                profile: profile.clone(),
                vehicle_id: login.vehicle_id,
                cars: cars.collect(),
                account: account.flatten(),
                options,
            };
            let progress = progress.entry(profile.clone()).or_default();
            if tick(&job, orders_at, progress, current_timestamp()).await {
                crate::workspace::triggers().want_change(0, Some(key));
            }
        }
        drop(at_work);
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}
