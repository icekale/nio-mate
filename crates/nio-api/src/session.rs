use crate::guards::cookie_header_value;
use nio_auth::{
    vehicle_key, Brand, DockerAccountStore, NioCar, Rights, SavedAccount, SavedAccounts, SavedLogin,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Opening,
    Renewing,
    Verifying,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Opening => "opening",
            Self::Renewing => "renewing",
            Self::Verifying => "verifying",
        }
    }
}

/// By car, the profile that has its records.
pub type Keepers = BTreeMap<String, String>;
/// Settles where the records of every car are, see `nio_store::Store::settle_keepers`.
pub type SettleKeepers = Arc<
    dyn Fn(&BTreeSet<String>, &[(String, String)], &Keepers) -> Result<Keepers, String>
        + Send
        + Sync,
>;

pub struct SessionCore {
    store: Option<DockerAccountStore>,
    /// Every login, in the order they were added.
    accounts: Vec<SavedAccount>,
    /// `account_key` of the login that devices without a choice of their own see.
    current: Option<String>,
    settings: Option<String>,
    pub phase: Phase,
    pub notice: String,
    /// The notice a failed refresh left, and the car whose next reading settles it. Without a car
    /// it was the network, and any answer does.
    passing: Option<(String, Option<String>)>,
    /// The last reading of each car, by its key.
    readings: BTreeMap<String, Value>,
    pub restored: bool,
    pub alerts: Vec<Value>,
    /// Where the records of the cars are. A car that is missing here has them with its account.
    keepers: Keepers,
    settle: Option<SettleKeepers>,
    /// Only for a visitor: the accounts whose points and benefits are shown.
    shared: Option<BTreeSet<String>>,
}

impl SessionCore {
    pub fn open(
        session_file: impl AsRef<Path>,
        key_file: impl AsRef<Path>,
    ) -> Result<Self, String> {
        let store = DockerAccountStore::open(
            session_file.as_ref().to_path_buf(),
            key_file.as_ref().to_path_buf(),
        )
        .map_err(|e| e.to_string())?;
        let saved = store.read_all().map_err(|e| e.to_string())?;
        let mut core = Self::memory(None);
        core.store = Some(store);
        core.current = saved.current.clone();
        core.settings = saved.settings.clone();
        core.accounts = saved.into_accounts();
        core.restored = !core.accounts.is_empty();
        Ok(core)
    }

    pub fn memory(account: Option<SavedAccount>) -> Self {
        Self {
            store: None,
            restored: account.is_some(),
            accounts: account.into_iter().collect(),
            current: None,
            settings: None,
            phase: Phase::Idle,
            notice: String::new(),
            passing: None,
            readings: BTreeMap::new(),
            alerts: Vec::new(),
            keepers: Keepers::new(),
            settle: None,
            shared: None,
        }
    }

    /// From now on `settle` is asked whenever the accounts or their cars change.
    pub fn keep_records_with(&mut self, settle: SettleKeepers) {
        self.settle = Some(settle);
        self.settle_keepers();
    }

    fn settle_keepers(&mut self) {
        let Some(settle) = &self.settle else {
            return;
        };
        let mut listed = Vec::new();
        for SavedAccount { login, .. } in &self.accounts {
            let cars = login.cars.iter();
            listed.extend(cars.map(|car| (login.profile.clone(), car.id.clone())));
        }
        let readers = self.readers().into_iter();
        let readers = readers
            .map(|(car, place)| (car.to_string(), self.accounts[place].login.profile.clone()));
        let profiles = self.accounts.iter();
        let profiles = profiles.map(|account| account.login.profile.clone());
        match settle(&profiles.collect(), &listed, &readers.collect()) {
            Ok(keepers) => self.keepers = keepers,
            Err(err) => eprintln!("[nio-api] 车辆记录的位置没有更新: {err}"),
        }
    }

    /// The profile that has the records of this car, which the account of `profile` reads. It names
    /// the car everywhere, so that a car keeps its key when another account goes on with it.
    pub fn keeper<'a>(&'a self, profile: &'a str, vehicle_id: &str) -> &'a str {
        self.keepers.get(vehicle_id).map_or(profile, String::as_str)
    }

    pub fn keepers(&self) -> &Keepers {
        &self.keepers
    }

    pub fn car_key(&self, login: &SavedLogin, vehicle_id: &str) -> String {
        vehicle_key(self.keeper(&login.profile, vehicle_id), vehicle_id)
    }

    /// The pages name a car by this key; a login without cars has one too.
    fn shown_key(&self, login: &SavedLogin) -> String {
        match login.vehicle_id.as_deref() {
            Some(car) => self.car_key(login, car),
            None => vehicle_key(&login.profile, "account"),
        }
    }

    /// Which of the accounts reads each car, by their place: the first one that still can. Without
    /// any it stays with the first that has it.
    fn readers(&self) -> BTreeMap<&str, usize> {
        let mut readers: BTreeMap<&str, (bool, usize)> = BTreeMap::new();
        for (place, account) in self.accounts.iter().enumerate() {
            for car in &account.login.cars {
                // NIO's list may lack it already, see `actions.rs`.
                let idle = account.expired() || account.missing_cars.contains_key(&car.id);
                let rank = (idle, place);
                let reader = readers.entry(&car.id).or_insert(rank);
                *reader = rank.min(*reader);
            }
        }
        let readers = readers.into_iter();
        readers.map(|(car, (_, place))| (car, place)).collect()
    }

    /// What a visitor sees of the logins. Cars and accounts that are not in `rights` do not exist
    /// here, so nothing asked of the result can name them.
    pub fn seen_by(&self, rights: &Rights) -> Self {
        let readers = self.readers();
        let mut accounts = Vec::new();
        for (place, account) in self.accounts.iter().enumerate() {
            let mut seen = account.clone();
            seen.login.cars.retain(|car| {
                let reads = readers.get(car.id.as_str()) == Some(&place);
                reads && rights.cars.contains(&self.car_key(&account.login, &car.id))
            });
            let cars = &seen.login.cars;
            let selected = seen.login.vehicle_id.take();
            let selected = selected.filter(|id| cars.iter().any(|car| car.id == *id));
            seen.login.vehicle_id = selected.or(cars.first().map(|car| car.id.clone()));
            let shared = rights.accounts.contains(&account.login.account_key());
            if !shared {
                seen.ordered.clear();
            }
            // Its number counts the accounts that are left out here too.
            let title = self.title_of(account);
            if title != account.title() {
                seen.name = Some(title);
            }
            if shared || !seen.login.cars.is_empty() {
                accounts.push(seen);
            }
        }
        let with_car = || {
            let accounts = accounts.iter();
            accounts.filter(|account| account.login.vehicle_id.is_some())
        };
        let current = with_car()
            .find(|account| Some(account.login.account_key()) == self.current)
            .or(with_car().find(|account| !account.expired()))
            .or(with_car().next())
            .map(|account| account.login.account_key());
        let operates = rights.level >= nio_auth::Level::Operate;
        Self {
            store: None,
            current,
            settings: self.settings_profile().map(str::to_string),
            phase: self.phase,
            notice: if operates {
                self.notice.clone()
            } else {
                String::new()
            },
            passing: None,
            readings: self.readings.clone(),
            keepers: self.keepers.clone(),
            settle: None,
            restored: self.restored,
            alerts: match rights.accounts.is_empty() {
                true => Vec::new(),
                false => self.alerts.clone(),
            },
            shared: Some(rights.accounts.clone()),
            accounts,
        }
    }

    pub fn accounts(&self) -> &[SavedAccount] {
        &self.accounts
    }

    pub fn account_by_key(&self, key: &str) -> Option<&SavedAccount> {
        self.accounts
            .iter()
            .find(|account| account.login.account_key() == key)
    }

    /// The login that is shown without a choice: the one chosen last, also after it has ended,
    /// because its records can still be looked at. Before any choice it is one that works.
    pub fn account(&self) -> Option<&SavedAccount> {
        let current = self.current.as_deref();
        let current = current.and_then(|key| self.account_by_key(key));
        let working = self.accounts.iter().find(|account| !account.expired());
        current.or(working).or(self.accounts.first())
    }

    /// What tells this account from the others: its name, or its brand with a number.
    pub fn title_of(&self, account: &SavedAccount) -> String {
        let key = account.login.account_key();
        let same = |other: &&SavedAccount| {
            other.name.is_none() && other.login.brand == account.login.brand
        };
        let same: Vec<_> = self.accounts.iter().filter(same).collect();
        let place = same.iter().position(|a| a.login.account_key() == key);
        match place {
            Some(place) if same.len() > 1 => format!("{} · {}", account.title(), place + 1),
            _ => account.title().to_string(),
        }
    }

    /// The profile of the account that was added first, see `nio_auth::SavedAccounts`.
    pub fn settings_profile(&self) -> Option<&str> {
        let first = self.accounts.first();
        self.settings
            .as_deref()
            .or(first.map(|account| account.login.profile.as_str()))
    }

    /// Nothing changes here when the file cannot be written.
    fn save(&mut self, accounts: Vec<SavedAccount>, current: Option<String>) -> Result<(), String> {
        let settings = accounts.first().map(|first| {
            let shared = self.settings_profile();
            shared.unwrap_or(&first.login.profile).to_string()
        });
        if let Some(store) = self.store.as_ref() {
            let mut saved = SavedAccounts::new(&accounts, current.clone());
            saved.settings = settings.clone();
            store.write_all(&saved).map_err(|e| e.to_string())?;
        }
        self.accounts = accounts;
        self.current = current;
        self.settings = settings;
        self.settle_keepers();
        Ok(())
    }

    /// Saves this login in place of its earlier version, or next to the others. `None` removes the
    /// one shown first.
    pub fn persist(&mut self, next: Option<SavedAccount>) -> Result<(), String> {
        let Some(next) = next else {
            let key = self.account().map(|account| account.login.account_key());
            return key.map_or(Ok(()), |key| self.remove(&key));
        };
        let key = next.login.account_key();
        let mut accounts = self.accounts.clone();
        match accounts.iter_mut().find(|a| a.login.account_key() == key) {
            Some(saved) => *saved = next,
            None => accounts.push(next),
        }
        self.save(accounts, self.current.clone())
    }

    /// Changes one login if it is still there.
    pub fn update(&mut self, key: &str, change: impl FnOnce(&mut SavedAccount)) -> bool {
        let Some(mut account) = self.account_by_key(key).cloned() else {
            return false;
        };
        change(&mut account);
        self.persist(Some(account)).is_ok()
    }

    /// Stops reading an account whose records stay. Signing in again goes on with them.
    pub fn unbind(&mut self, key: &str, now: i64) -> Result<(), String> {
        let mut account = self.account_by_key(key).cloned().ok_or("没有这个账号")?;
        account.unbind(now);
        self.persist(Some(account))
    }

    /// Takes one account off the list, with its cars. The records stay on the disk and come back
    /// when it signs in again.
    pub fn remove(&mut self, key: &str) -> Result<(), String> {
        let mut accounts = self.accounts.clone();
        accounts.retain(|account| account.login.account_key() != key);
        let current = self.current.clone().filter(|current| current != key);
        self.save(accounts, current)
    }

    /// Devices without a choice of their own see this car from now on.
    pub fn show_first(&mut self, login: &SavedLogin) -> Result<(), String> {
        let key = login.account_key();
        let mut accounts = self.accounts.clone();
        for account in &mut accounts {
            if account.login.account_key() == key {
                account.login.vehicle_id = login.vehicle_id.clone();
            }
        }
        self.save(accounts, Some(key))
    }

    pub fn has_active_account(&self) -> bool {
        self.accounts.iter().any(|account| !account.expired())
    }

    /// Every login with the cars it reads, also one that has ended: the records are here and do not
    /// need NIO. A car that several logins can see is listed once, see [`Self::readers`].
    pub fn logins(&self) -> Vec<SavedLogin> {
        let readers = self.readers();
        let mut logins = Vec::new();
        for (place, account) in self.accounts.iter().enumerate() {
            let mut login = account.login.clone();
            let elsewhere = |id: &str| readers.get(id).is_some_and(|reader| *reader != place);
            login.cars.retain(|car| !elsewhere(&car.id));
            if login.vehicle_id.as_deref().is_some_and(elsewhere) {
                login.vehicle_id = login.cars.first().map(|car| car.id.clone());
            }
            logins.push(login);
        }
        logins
    }

    /// Those of [`Self::logins`] that NIO still accepts. Only these can read anything new.
    pub fn active_logins(&self) -> Vec<SavedLogin> {
        let mut logins = self.logins();
        logins.retain(|login| !self.ended(login));
        logins
    }

    /// Whether NIO no longer accepts this login.
    pub fn ended(&self, login: &SavedLogin) -> bool {
        let account = self.account_by_key(&login.account_key());
        account.is_some_and(SavedAccount::expired)
    }

    /// The one of these logins that this car belongs to, with the car selected.
    fn login_where(
        &self,
        logins: Vec<SavedLogin>,
        wanted: impl Fn(&SavedLogin) -> bool,
    ) -> Option<SavedLogin> {
        let named = |login: &SavedLogin| self.shared.is_none() || login.vehicle_id.is_some();
        logins.into_iter().filter(named).find_map(|login| {
            if wanted(&login) {
                return Some(login);
            }
            login.cars.iter().find_map(|car| {
                let mut login = login.clone();
                login.vehicle_id = Some(car.id.clone());
                wanted(&login).then_some(login)
            })
        })
    }

    pub fn login_by_key(&self, key: &str) -> Option<SavedLogin> {
        self.login_where(self.logins(), |login| self.shown_key(login) == key)
    }

    /// The login that reads this car.
    pub fn login_of_car(&self, vehicle_id: &str) -> Option<SavedLogin> {
        self.login_where(self.active_logins(), |login| {
            login.vehicle_id.as_deref() == Some(vehicle_id)
        })
    }

    pub fn login_of_account(&self, key: &str) -> Option<SavedLogin> {
        let mut logins = self.logins().into_iter();
        logins.find(|login| login.account_key() == key)
    }

    /// The login whose car is read first: the one that reads the chosen car if it works, else the
    /// current one, else the first that does.
    pub fn first_working(&self) -> Option<SavedLogin> {
        let current = self.current.as_deref();
        let current = current.and_then(|key| self.account_by_key(key));
        let chosen = current.and_then(|account| account.login.vehicle_id.as_deref());
        if let Some(login) = chosen.and_then(|car| self.login_of_car(car)) {
            return Some(login);
        }
        let mut logins = self.active_logins();
        let current = |login: &SavedLogin| Some(login.account_key()) == self.current;
        let place = logins.iter().position(current).unwrap_or(0);
        (place < logins.len()).then(|| logins.swap_remove(place))
    }

    /// The car a device chose, or the one shown without a choice.
    pub fn shown(&self, key: Option<&str>) -> Option<SavedLogin> {
        let chosen = key.and_then(|key| self.login_by_key(key));
        chosen.or_else(|| {
            let account = &self.account()?.login;
            let car = account.vehicle_id.as_deref();
            // Another account may go on reading its car.
            let reader = car.and_then(|car| {
                self.login_where(self.logins(), |login| {
                    login.vehicle_id.as_deref() == Some(car)
                })
            });
            let login = reader.or_else(|| self.login_of_account(&account.account_key()));
            login.filter(|login| self.shared.is_none() || login.vehicle_id.is_some())
        })
    }

    pub fn shares(&self, account_key: &str) -> bool {
        let shared = self.shared.as_ref();
        shared.is_none_or(|shared| shared.contains(account_key))
    }

    /// Check-ins, benefits and stock exist only for NIO accounts, so another brand's car does not
    /// hide them. `None` without such an account, or when none is shared with this visitor. One
    /// that works goes before one that has ended.
    pub fn nio_login(&self, login: &SavedLogin) -> Option<SavedLogin> {
        let fits =
            |login: &SavedLogin| login.brand == Brand::Nio && self.shares(&login.account_key());
        if fits(login) {
            return Some(login.clone());
        }
        let logins = self.active_logins().into_iter().chain(self.logins());
        logins.into_iter().find(fits)
    }

    /// The working NIO accounts, whose check-ins are shown, `first` ahead: profile, key and what the
    /// pages call them.
    pub fn nio_accounts(&self, first: Option<&str>) -> Vec<(String, String, String)> {
        let shown = |login: &SavedLogin| {
            let key = login.account_key();
            let fits = login.brand == Brand::Nio && self.shares(&key);
            let account = self.account_by_key(&key).filter(|_| fits)?;
            Some((login.profile.clone(), key, self.title_of(account)))
        };
        let mut accounts: Vec<_> = self.active_logins().iter().filter_map(shown).collect();
        accounts.sort_by_key(|(profile, _, _)| Some(profile.as_str()) != first);
        accounts
    }

    /// Every car, with the profile that has its records.
    pub fn garage(&self) -> Vec<(String, NioCar)> {
        self.cars_of(self.logins())
    }

    /// One person has the same profile with every brand.
    pub fn cars_of_person(&self, profile: &str) -> Vec<NioCar> {
        let own = self.logins().into_iter();
        let own = own.filter(|login| login.profile == profile);
        own.flat_map(|login| login.cars).collect()
    }

    /// Those of [`Self::garage`] that are read.
    pub fn cars_read(&self) -> Vec<(String, NioCar)> {
        self.cars_of(self.active_logins())
    }

    /// The ids of the cars that are no longer read, because their login has ended.
    pub fn cars_ended(&self) -> BTreeSet<String> {
        self.car_ids(|account| account.expired())
    }

    /// Those of [`Self::cars_ended`] whose account the owner has unbound.
    pub fn cars_unbound(&self) -> BTreeSet<String> {
        self.car_ids(|account| account.unbound())
    }

    fn car_ids(&self, wanted: impl Fn(&SavedAccount) -> bool) -> BTreeSet<String> {
        let mut logins = self.logins();
        logins.retain(|login| {
            self.account_by_key(&login.account_key())
                .is_some_and(&wanted)
        });
        let cars = self.cars_of(logins).into_iter();
        cars.map(|(_, car)| car.id).collect()
    }

    fn cars_of(&self, logins: Vec<SavedLogin>) -> Vec<(String, NioCar)> {
        let mut cars = Vec::new();
        for login in logins {
            for car in login.cars {
                let keeper = self.keeper(&login.profile, &car.id).to_string();
                cars.push((keeper, car));
            }
        }
        cars
    }

    /// Every car and account a visitor could be shown, also those of a login that has expired.
    pub fn shareable(&self) -> (Vec<Value>, Vec<Value>) {
        let mut cars = Vec::new();
        for login in self.logins() {
            for car in &login.cars {
                cars.push(json!({
                    "key": self.car_key(&login, &car.id),
                    "name": car.name,
                    "account": login.account_key(),
                }));
            }
        }
        let account = |account: &SavedAccount| {
            json!({
                "key": account.login.account_key(),
                "title": self.title_of(account),
                "brand": account.login.brand,
            })
        };
        (cars, self.accounts.iter().map(account).collect())
    }

    /// Like the next two, by the profile that has the records.
    pub fn set_reading(&mut self, profile: &str, vehicle_id: &str, reading: Value) {
        let key = vehicle_key(profile, vehicle_id);
        self.settle_notice(Some(&key));
        self.readings.insert(key, reading);
    }

    /// A notice that goes away by itself once `car` is read again, or any car without one.
    pub fn refresh_failed(&mut self, notice: String, car: Option<String>) {
        self.notice = notice.clone();
        self.passing = Some((notice, car));
    }

    /// NIO answered, about `car` if there is one. Notices about anything else than a failed refresh
    /// stay, such as a phone number that belongs to another account.
    pub fn settle_notice(&mut self, car: Option<&str>) {
        let settled = self.passing.as_ref().is_some_and(|(notice, about)| {
            *notice == self.notice && (about.is_none() || about.as_deref() == car)
        });
        if settled {
            self.notice.clear();
            self.passing = None;
        }
    }

    pub fn forget_reading(&mut self, profile: &str, vehicle_id: &str) {
        self.readings.remove(&vehicle_key(profile, vehicle_id));
    }

    pub fn reading(&self, profile: &str, vehicle_id: &str) -> Option<&Value> {
        self.readings.get(&vehicle_key(profile, vehicle_id))
    }

    pub fn start_login(&mut self) {
        self.phase = Phase::Opening;
        self.notice.clear();
    }

    pub fn finish_visit(&mut self) {
        self.phase = Phase::Idle;
    }

    fn vehicles_json(&self, shown: &SavedLogin) -> Vec<Value> {
        let selected = self.shown_key(shown);
        let unbound = self.cars_unbound();
        let car_json = |login: &SavedLogin, car: &NioCar| {
            let keeper = self.keeper(&login.profile, &car.id);
            let key = vehicle_key(keeper, &car.id);
            let mut entry = json!({
                "id": car.id,
                "name": car.name,
                "selected": key == selected,
                "account": login.account_key(),
                "brand": login.brand,
                "key": key,
            });
            if let Some(model) = &car.model {
                entry["model"] = json!(model);
            }
            if let Some(image) = car.image_path(keeper) {
                entry["image"] = json!(image);
            }
            if self.ended(login) {
                // Nothing reads it, so it counts as paused for whoever does not know `expired`.
                entry["paused"] = json!(true);
                entry["expired"] = json!(true);
            }
            if unbound.contains(&car.id) {
                entry["unbound"] = json!(true);
            }
            entry
        };
        let logins = self.logins();
        let cars = logins.iter().flat_map(|login| {
            let car_json = &car_json;
            login.cars.iter().map(move |car| car_json(login, car))
        });
        cars.collect()
    }

    fn accounts_json(&self) -> Vec<Value> {
        let logins = self.logins();
        let account_json = |account: &SavedAccount| {
            let key = account.login.account_key();
            let login = logins.iter().find(|login| login.account_key() == key);
            let cars = login.map_or(&[][..], |login| &login.cars);
            let others = self.accounts.iter().filter(|other| !other.expired());
            let others = others.map(|account| &account.login);
            let mut others = others.filter(|other| other.account_key() != key);
            // The other one goes on with these when this account stops.
            let own = |car: &NioCar| cars.iter().any(|own| own.id == car.id);
            let overlaps = others.any(|other| other.cars.iter().any(own));
            json!({
                "title": self.title_of(account),
                "name": account.name,
                "brand": account.login.brand,
                "result": account.result,
                "expiresAt": account.login.expires_at,
                "checkedAt": account.checked_at,
                "nextAt": account.next_at,
                "unbound": account.unbound(),
                "cars": cars.len(),
                "overlaps": overlaps,
                "ordered": account.ordered,
                // Whether the page 「自动任务」 has something about it. By now each brand does;
                // versions before this one left Firefly out.
                "tasks": true,
                // Whether this caller may see its points and benefits.
                "shared": self.shares(&key),
                "key": key,
            })
        };
        self.accounts.iter().map(account_json).collect()
    }

    /// What the pages see of the logins. `key` is the car this device chose.
    pub fn public_state(&self, key: Option<&str>) -> Value {
        let shown = self.shown(key);
        let session = shown.as_ref().and_then(|login| {
            let account = self.account_by_key(&login.account_key())?;
            let key = self.shown_key(login);
            let nio = self.nio_login(login);
            Some(json!({
                "expiresAt": login.expires_at,
                "checkedAt": account.checked_at,
                "rotatedAt": account.rotated_at,
                "extendedAt": account.extended_at,
                "nextAt": account.next_at,
                "result": account.result,
                "unbound": account.unbound(),
                "verification": self.readings.get(&key),
                "restored": self.restored,
                "alerts": self.alerts,
                "brand": login.brand,
                "account": login.account_key(),
                "nioAccount": nio.map(|login| login.account_key()),
                "vehicles": self.vehicles_json(login),
                "workspaceKey": key,
            }))
        });
        json!({
            "phase": self.phase.as_str(),
            "notice": self.notice,
            "session": session,
            "accounts": self.accounts_json(),
        })
    }
}

pub fn is_session_route(path: &str) -> bool {
    matches!(
        path,
        "/api/session"
            | "/api/verify"
            | "/api/select"
            | "/api/logout"
            | "/api/login/code"
            | "/api/login/native"
            | "/api/renew"
            | "/api/account-name"
    )
}

/// Extracts a cookie value from a header; exposed for server request handling.
pub fn cookie(header: Option<&str>, name: &str) -> Option<String> {
    cookie_header_value(header, name).map(str::to_string)
}
