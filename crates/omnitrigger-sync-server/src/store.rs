use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use omnitrigger_sync::{
    wheels, Account, Collection, Commit, PairTicket, Snapshot, WorkspaceData, MAX_BODY_BYTES,
    PAIR_SECONDS,
};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{de::DeserializeOwned, Serialize};
use sha2::{Digest, Sha256};
use std::{
    path::Path,
    sync::{Mutex, MutexGuard},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

const SESSION_SECONDS: u64 = 30 * 24 * 60 * 60;
const LOGIN_WINDOW_SECONDS: u64 = 300;
const MAX_ATTEMPTS: u32 = 8;
const MAX_ACTIVE_PAIRS: u32 = 512;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    TooLarge,
    Unauthorized,
    NotLinked,
    WrongPin,
    Expired,
    Busy,
    Taken,
    Unavailable,
}

impl From<rusqlite::Error> for Error {
    fn from(_: rusqlite::Error) -> Self {
        Self::Unavailable
    }
}

impl From<serde_json::Error> for Error {
    fn from(_: serde_json::Error) -> Self {
        Self::Unavailable
    }
}

pub struct Store {
    connection: Mutex<Connection>,
}

pub enum AlinkoProof<'a> {
    LegacyPin(&'a str),
    DeviceHash(&'a str),
}

// 设备只能凭会话访问。主站请求验签并登记一次性请求编号后才产生关联账号。
enum Owner<'a> {
    Device(&'a str),
    Website(&'a WebAccount),
}

pub(super) struct WebAccount(Uuid);

impl Owner<'_> {
    fn id(self, connection: &Connection) -> Result<Uuid, Error> {
        match self {
            Self::Device(hash) => Ok(account(connection, hash, now()?)?.id),
            Self::Website(user) => Ok(user.0),
        }
    }
}

impl Store {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        Self::initialize(Connection::open(path)?)
    }

    fn initialize(connection: Connection) -> rusqlite::Result<Self> {
        connection.busy_timeout(Duration::from_secs(3))?;
        connection.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS accounts (
                 id TEXT PRIMARY KEY NOT NULL,
                 name TEXT UNIQUE NOT NULL,
                 password TEXT NOT NULL,
                 revision INTEGER NOT NULL DEFAULT 0 CHECK (revision >= 0),
                 workspace TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS gesture_workspaces (
                 account_id TEXT PRIMARY KEY NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
                 revision INTEGER NOT NULL CHECK (revision >= 0),
                 workspace TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS wheel_workspaces (
                 account_id TEXT PRIMARY KEY NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
                 revision INTEGER NOT NULL CHECK (revision >= 0),
                 workspace TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS pairs (
                 code TEXT PRIMARY KEY NOT NULL,
                 token_hash TEXT UNIQUE NOT NULL,
                 expires INTEGER NOT NULL,
                 attempts INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS alinko_identities (
                 subject TEXT PRIMARY KEY NOT NULL,
                 account_id TEXT UNIQUE NOT NULL REFERENCES accounts(id),
                 display_name TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS sessions (
                 token_hash TEXT PRIMARY KEY NOT NULL,
                 account_id TEXT NOT NULL REFERENCES accounts(id),
                 expires INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS login_rate (
                 name TEXT PRIMARY KEY NOT NULL,
                 expires INTEGER NOT NULL,
                 attempts INTEGER NOT NULL
             );",
        )?;
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    fn connection(&self) -> Result<MutexGuard<'_, Connection>, Error> {
        self.connection.lock().map_err(|_| Error::Unavailable)
    }

    pub fn create_pair(&self, hash: &str) -> Result<PairTicket, Error> {
        if hash.len() != 64 || !hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err(Error::Invalid);
        }
        let now = now()?;
        let mut connection = self.connection()?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM pairs WHERE expires <= ?1", [now])?;
        tx.execute("DELETE FROM sessions WHERE expires <= ?1", [now])?;
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE token_hash = ?1)",
            [hash],
            |row| row.get::<_, bool>(0),
        )? {
            return Err(Error::Invalid);
        }
        let existing = tx
            .query_row(
                "SELECT code FROM pairs WHERE token_hash = ?1",
                [hash],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        if let Some(code) = existing {
            let code = Uuid::parse_str(&code).map_err(|_| Error::Unavailable)?;
            tx.commit()?;
            return Ok(PairTicket { code });
        }
        let pending = tx.query_row("SELECT COUNT(*) FROM pairs", [], |row| row.get::<_, u32>(0))?;
        if pending >= MAX_ACTIVE_PAIRS {
            return Err(Error::Busy);
        }
        let code = Uuid::new_v4();
        tx.execute(
            "INSERT INTO pairs (code, token_hash, expires) VALUES (?1, ?2, ?3)",
            params![code.to_string(), hash, now + PAIR_SECONDS],
        )?;
        tx.commit()?;
        Ok(PairTicket { code })
    }

    pub fn check_pair(&self, code: Uuid) -> Result<(), Error> {
        let connection = self.connection()?;
        pair_hash(&connection, code, now()?).map(drop)
    }

    pub fn approve(
        &self,
        code: Uuid,
        name: &str,
        password: &str,
        register: bool,
    ) -> Result<(), Error> {
        let name = normalize_name(name)?;
        if password.is_empty()
            || password.len() > 1024
            || (register && password.chars().count() < 14)
        {
            return Err(Error::Invalid);
        }
        let (hash, existing) = self.reserve_attempt(code, &name)?;
        let registration = if register {
            if existing.is_some() {
                return Err(Error::Taken);
            }
            let mut salt = [0; 16];
            getrandom::fill(&mut salt).map_err(|_| Error::Unavailable)?;
            let salt = SaltString::encode_b64(&salt).map_err(|_| Error::Unavailable)?;
            let hashed = Argon2::default()
                .hash_password(password.as_bytes(), &salt)
                .map_err(|_| Error::Unavailable)?
                .to_string();
            Some((Uuid::new_v4().to_string(), hashed))
        } else {
            let Some((_, stored)) = &existing else {
                return Err(Error::Unauthorized);
            };
            let hashed = PasswordHash::new(stored).map_err(|_| Error::Unavailable)?;
            Argon2::default()
                .verify_password(password.as_bytes(), &hashed)
                .map_err(|_| Error::Unauthorized)?;
            None
        };

        let now = now()?;
        let mut connection = self.connection()?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if pair_hash(&tx, code, now)? != hash {
            return Err(Error::Expired);
        }
        let account_id = if let Some((id, password)) = registration {
            if tx.execute(
                "INSERT INTO accounts (id, name, password, workspace)
                 VALUES (?1, ?2, ?3, ?4) ON CONFLICT(name) DO NOTHING",
                params![
                    id,
                    name,
                    password,
                    serde_json::to_string(&WorkspaceData::default())?
                ],
            )? == 0
            {
                return Err(Error::Taken);
            }
            id
        } else {
            existing.ok_or(Error::Unauthorized)?.0
        };
        tx.execute("DELETE FROM login_rate WHERE name = ?1", [&name])?;
        issue_session(tx, code, &hash, &account_id, now)
    }

    pub fn approve_alinko(
        &self,
        code: Uuid,
        subject: &str,
        display_name: &str,
        proof: AlinkoProof<'_>,
    ) -> Result<(), Error> {
        let now = now()?;
        let mut connection = self.connection()?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let hash = pair_hash(&tx, code, now)?;
        match proof {
            AlinkoProof::DeviceHash(device) => {
                if device != hash {
                    return Err(Error::Unauthorized);
                }
            }
            AlinkoProof::LegacyPin(pin) => {
                if tx.execute(
                    "UPDATE pairs SET attempts = attempts + 1 WHERE code = ?1 AND attempts < ?2",
                    params![code.to_string(), MAX_ATTEMPTS],
                )? == 0
                {
                    return Err(Error::Busy);
                }
                if pin != omnitrigger_sync::pairing_pin(&hash) {
                    tx.commit()?;
                    return Err(Error::WrongPin);
                }
            }
        }
        // 只按固定发行方的 sub 查找。账号显示名可变，也可能与本地密码账号重名。
        let existing: Option<String> = tx
            .query_row(
                "SELECT account_id FROM alinko_identities WHERE subject = ?1",
                [subject],
                |row| row.get(0),
            )
            .optional()?;
        let id = if let Some(id) = existing {
            tx.execute(
                "UPDATE alinko_identities SET display_name = ?1 WHERE subject = ?2",
                params![display_name, subject],
            )?;
            id
        } else {
            let id = Uuid::new_v4().to_string();
            // @ 不属于本地账号名字符集，密码登录也无法选中该行。
            tx.execute(
                "INSERT INTO accounts (id, name, password, workspace) VALUES (?1, ?2, '', ?3)",
                params![
                    id,
                    format!("@{id}"),
                    serde_json::to_string(&WorkspaceData::default())?
                ],
            )?;
            tx.execute(
                "INSERT INTO alinko_identities (subject, account_id, display_name) VALUES (?1, ?2, ?3)",
                params![subject, id, display_name],
            )?;
            id
        };
        issue_session(tx, code, &hash, &id, now)
    }

    /// 先登记认证尝试，再在数据库锁之外做口令哈希。
    fn reserve_attempt(
        &self,
        code: Uuid,
        name: &str,
    ) -> Result<(String, Option<(String, String)>), Error> {
        let now = now()?;
        let mut connection = self.connection()?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let hash = pair_hash(&tx, code, now)?;
        tx.execute("DELETE FROM login_rate WHERE expires <= ?1", [now])?;
        if tx.execute(
            "UPDATE pairs SET attempts = attempts + 1 WHERE code = ?1 AND attempts < ?2",
            params![code.to_string(), MAX_ATTEMPTS],
        )? == 0
        {
            return Err(Error::Busy);
        }
        if tx.execute(
            "INSERT INTO login_rate VALUES (?1, ?2, 1)
             ON CONFLICT(name) DO UPDATE SET attempts = attempts + 1 WHERE attempts < ?3",
            params![name, now + LOGIN_WINDOW_SECONDS, MAX_ATTEMPTS],
        )? == 0
        {
            tx.commit()?;
            return Err(Error::Busy);
        }
        let account = tx
            .query_row(
                "SELECT id, password FROM accounts WHERE name = ?1",
                [name],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        tx.commit()?;
        Ok((hash, account))
    }

    pub fn account(&self, hash: &str) -> Result<Account, Error> {
        let connection = self.connection()?;
        account(&connection, hash, now()?)
    }

    pub(super) fn init_website(&self) -> Result<(), Error> {
        self.connection()?.execute_batch(
            "CREATE TABLE IF NOT EXISTS web_nonces (
                nonce TEXT PRIMARY KEY NOT NULL,
                expires INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS web_expiry ON web_nonces(expires);",
        )?;
        Ok(())
    }

    pub(super) fn website_account(
        &self,
        subject: &str,
        nonce: &str,
        issued: u64,
    ) -> Result<WebAccount, Error> {
        // 只记录随机数和过期时间，服务重启也不能重用仍有效的签名。
        const WINDOW: u64 = 30;
        let mut connection = self.connection()?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let time = now()?;
        if issued.abs_diff(time) > WINDOW {
            return Err(Error::Unauthorized);
        }
        tx.execute("DELETE FROM web_nonces WHERE expires < ?1", [time])?;
        if tx.execute(
            "INSERT INTO web_nonces VALUES (?1, ?2) ON CONFLICT(nonce) DO NOTHING",
            params![nonce, issued + WINDOW],
        )? == 0
        {
            return Err(Error::Unauthorized);
        }
        let account_id: Option<String> = tx
            .query_row(
                "SELECT account_id FROM alinko_identities WHERE subject = ?1",
                [subject],
                |row| row.get(0),
            )
            .optional()?;
        tx.commit()?;
        let id = Uuid::parse_str(&account_id.ok_or(Error::NotLinked)?)
            .map_err(|_| Error::Unavailable)?;
        Ok(WebAccount(id))
    }

    pub fn revoke(&self, hash: &str) -> Result<(), Error> {
        let mut connection = self.connection()?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM sessions WHERE token_hash = ?1", [hash])?;
        tx.execute("DELETE FROM pairs WHERE token_hash = ?1", [hash])?;
        tx.commit()?;
        Ok(())
    }

    pub fn workspace(&self, hash: &str, collection: Collection) -> Result<Snapshot, Error> {
        self.triggers(Owner::Device(hash), collection, None)
            .map(|(_, snapshot)| snapshot)
    }

    pub fn commit(
        &self,
        hash: &str,
        collection: Collection,
        pending: Commit,
    ) -> Result<(bool, Snapshot), Error> {
        self.triggers(Owner::Device(hash), collection, Some(pending))
    }

    pub fn wheels(&self, hash: &str) -> Result<wheels::Snapshot, Error> {
        self.layouts(Owner::Device(hash), None)
            .map(|(_, snapshot)| snapshot)
    }

    pub fn commit_wheels(
        &self,
        hash: &str,
        pending: wheels::Commit,
    ) -> Result<(bool, wheels::Snapshot), Error> {
        self.layouts(Owner::Device(hash), Some(pending))
    }

    fn triggers(
        &self,
        owner: Owner<'_>,
        collection: Collection,
        pending: Option<Commit>,
    ) -> Result<(bool, Snapshot), Error> {
        let (applied, revision, data) = trigger_table(collection).access(
            self,
            owner,
            pending.map(|input| (input.base_revision, input.data)),
        )?;
        Ok((applied, Snapshot { revision, data }))
    }

    fn layouts(
        &self,
        owner: Owner<'_>,
        pending: Option<wheels::Commit>,
    ) -> Result<(bool, wheels::Snapshot), Error> {
        let (applied, revision, data) = WHEELS.access(
            self,
            owner,
            pending.map(|input| (input.base_revision, input.data)),
        )?;
        Ok((applied, wheels::Snapshot { revision, data }))
    }
}

impl WebAccount {
    pub(super) fn triggers(
        self,
        store: &Store,
        collection: Collection,
        pending: Option<Commit>,
    ) -> Result<(bool, Snapshot), Error> {
        store.triggers(Owner::Website(&self), collection, pending)
    }

    pub(super) fn layouts(
        self,
        store: &Store,
        pending: Option<wheels::Commit>,
    ) -> Result<(bool, wheels::Snapshot), Error> {
        store.layouts(Owner::Website(&self), pending)
    }
}

// 每张表固定其数据类型和校验规则。客户端不能通过请求字段选择表名或账号。
struct WorkspaceTable<T> {
    select: &'static str,
    write: &'static str,
    validate: fn(&T) -> Result<(), &'static str>,
    optional: bool,
}

fn trigger_table(collection: Collection) -> WorkspaceTable<WorkspaceData> {
    match collection {
        Collection::Basic => WorkspaceTable {
            select: "SELECT revision, workspace FROM accounts WHERE id = ?1",
            write: "UPDATE accounts SET revision = ?1, workspace = ?2 WHERE id = ?3",
            validate: WorkspaceData::validate,
            optional: false,
        },
        Collection::Gestures => WorkspaceTable {
            select: "SELECT revision, workspace FROM gesture_workspaces WHERE account_id = ?1",
            write: "INSERT INTO gesture_workspaces (revision, workspace, account_id) VALUES (?1, ?2, ?3)
                    ON CONFLICT(account_id) DO UPDATE SET revision = excluded.revision, workspace = excluded.workspace",
            validate: |data| Collection::Gestures.validate(data),
            optional: true,
        },
    }
}

const WHEELS: WorkspaceTable<wheels::Data> = WorkspaceTable {
    select: "SELECT revision, workspace FROM wheel_workspaces WHERE account_id = ?1",
    write: "INSERT INTO wheel_workspaces (revision, workspace, account_id) VALUES (?1, ?2, ?3)
            ON CONFLICT(account_id) DO UPDATE SET revision = excluded.revision, workspace = excluded.workspace",
    validate: wheels::Data::validate,
    optional: true,
};

impl<T: Default + DeserializeOwned + Serialize + Eq> WorkspaceTable<T> {
    fn read(&self, connection: &Connection, id: Uuid) -> Result<(u64, T), Error> {
        let stored: Option<(u64, String)> = connection
            .query_row(self.select, [id.to_string()], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?;
        let Some((revision, payload)) = stored else {
            // 旧账号首次保存手势或轮盘时才写入对应记录。
            return if self.optional {
                Ok((0, T::default()))
            } else {
                Err(Error::Unavailable)
            };
        };
        let data = serde_json::from_str(&payload)?;
        (self.validate)(&data).map_err(|_| Error::Unavailable)?;
        Ok((revision, data))
    }

    fn access(
        &self,
        store: &Store,
        owner: Owner<'_>,
        pending: Option<(u64, T)>,
    ) -> Result<(bool, u64, T), Error> {
        let Some((base_revision, data)) = pending else {
            let connection = store.connection()?;
            let (revision, current) = self.read(&connection, owner.id(&connection)?)?;
            return Ok((true, revision, current));
        };
        (self.validate)(&data).map_err(|_| Error::Invalid)?;
        let mut connection = store.connection()?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let id = owner.id(&tx)?;
        let (revision, current) = self.read(&tx, id)?;
        if current == data {
            // 客户端未收到前一次应答时，可以提交相同内容取得当前修订。
            return Ok((true, revision, current));
        }
        if revision != base_revision {
            return Ok((false, revision, current));
        }
        let revision = revision.checked_add(1).ok_or(Error::Unavailable)?;
        let payload = serde_json::to_string(&data)?;
        // 缺省字段序列化后可能增大。只写入客户端能完整读取的快照。
        let envelope = format!(r#"{{"revision":{revision},"data":}}"#);
        if envelope.len() + payload.len() > MAX_BODY_BYTES {
            return Err(Error::TooLarge);
        }
        tx.execute(self.write, params![revision, payload, id.to_string()])?;
        tx.commit()?;
        Ok((true, revision, data))
    }
}

fn issue_session(
    tx: rusqlite::Transaction<'_>,
    code: Uuid,
    hash: &str,
    account_id: &str,
    now: u64,
) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO sessions (token_hash, account_id, expires) VALUES (?1, ?2, ?3)",
        params![hash, account_id, now + SESSION_SECONDS],
    )?;
    tx.execute("DELETE FROM pairs WHERE code = ?1", [code.to_string()])?;
    tx.commit()?;
    Ok(())
}

fn now() -> Result<u64, Error> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Unavailable)?
        .as_secs())
}

fn normalize_name(name: &str) -> Result<String, Error> {
    if !(3..=32).contains(&name.len())
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err(Error::Invalid);
    }
    Ok(name.to_ascii_lowercase())
}

pub fn token_hash(token: &str) -> Option<String> {
    if token.len() != 43 {
        return None;
    }
    let bytes = URL_SAFE_NO_PAD.decode(token).ok()?;
    (bytes.len() == 32).then(|| format!("{:x}", Sha256::digest(bytes)))
}

fn pair_hash(connection: &Connection, code: Uuid, now: u64) -> Result<String, Error> {
    connection
        .query_row(
            "SELECT token_hash FROM pairs WHERE code = ?1 AND expires > ?2",
            params![code.to_string(), now],
            |row| row.get(0),
        )
        .optional()?
        .ok_or(Error::Expired)
}

fn account(connection: &Connection, hash: &str, now: u64) -> Result<Account, Error> {
    let (id, name): (String, String) = connection
        .query_row(
            "SELECT a.id, COALESCE(i.display_name, a.name)
             FROM accounts a JOIN sessions s ON a.id = s.account_id
             LEFT JOIN alinko_identities i ON a.id = i.account_id
             WHERE s.token_hash = ?1 AND s.expires > ?2",
            params![hash, now],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .ok_or(Error::Unauthorized)?;
    Ok(Account {
        id: Uuid::parse_str(&id).map_err(|_| Error::Unavailable)?,
        name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use omnitrigger_sync::{
        Collection::{Basic, Gestures},
        Theme,
    };

    fn register(store: &Store, material: u8, name: &str) -> String {
        let token = URL_SAFE_NO_PAD.encode([material; 32]);
        let hash = token_hash(&token).unwrap();
        let code = store.create_pair(&hash).unwrap().code;
        assert_eq!(store.account(&hash), Err(Error::Unauthorized));
        store
            .approve(code, name, "correct horse bathed", true)
            .unwrap();
        assert_eq!(store.check_pair(code), Err(Error::Expired));
        hash
    }

    #[test]
    fn alinko_subject_survives_rename_and_isolates_namesakes() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let password_account = register(&store, 1, "alex");
        let connect = |n, sub, name| {
            let hash = token_hash(&URL_SAFE_NO_PAD.encode([n; 32])).unwrap();
            let code = store.create_pair(&hash).unwrap().code;
            let pin = omnitrigger_sync::pairing_pin(&hash);
            assert_eq!(
                store.approve_alinko(code, sub, name, AlinkoProof::LegacyPin("wrong")),
                Err(Error::WrongPin)
            );
            assert_eq!(store.workspace(&hash, Basic), Err(Error::Unauthorized));
            store
                .approve_alinko(code, sub, name, AlinkoProof::LegacyPin(&pin))
                .unwrap();
            assert_eq!(
                store.approve_alinko(code, sub, name, AlinkoProof::LegacyPin(&pin)),
                Err(Error::Expired)
            );
            hash
        };
        let first = connect(2, "sub1", "alex");
        let data = WorkspaceData {
            theme: Some(Theme::Dark),
            ..Default::default()
        };
        store
            .commit(
                &first,
                Basic,
                Commit {
                    base_revision: 0,
                    data: data.clone(),
                },
            )
            .unwrap();
        let second = connect(3, "sub1", "更名");
        assert_eq!(store.account(&first).unwrap().name, "更名");
        assert_eq!(store.workspace(&second, Basic).unwrap().data, data);
        for other in [password_account, connect(4, "sub2", "alex")] {
            assert_eq!(store.workspace(&other, Basic).unwrap().revision, 0);
        }
        store.revoke(&first).unwrap();
        assert_eq!(store.workspace(&first, Basic), Err(Error::Unauthorized));
        assert!(store.workspace(&second, Basic).is_ok());
    }

    #[test]
    fn pin_attempts_are_bounded_across_logins_and_cancellation_invalidates_pair() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let hash = "a".repeat(64);
        let code = store.create_pair(&hash).unwrap().code;
        for _ in 0..MAX_ATTEMPTS {
            assert_eq!(
                store.approve_alinko(code, "s", "n", AlinkoProof::LegacyPin("wrong")),
                Err(Error::WrongPin)
            );
        }
        let pin = omnitrigger_sync::pairing_pin(&hash);
        assert_eq!(
            store.approve_alinko(code, "s", "n", AlinkoProof::LegacyPin(&pin)),
            Err(Error::Busy)
        );
        store.revoke(&hash).unwrap();
        assert_eq!(
            store.approve_alinko(code, "s", "n", AlinkoProof::LegacyPin(&pin)),
            Err(Error::Expired)
        );
    }

    #[test]
    fn two_devices_share_revisions_and_other_accounts_are_isolated() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let first = register(&store, 4, "first");
        let other = register(&store, 5, "other");
        let second = token_hash(&URL_SAFE_NO_PAD.encode([6; 32])).unwrap();
        let code = store.create_pair(&second).unwrap().code;
        assert_eq!(
            store.approve(code, "first", "wrong", false),
            Err(Error::Unauthorized)
        );
        store
            .approve(code, "FIRST", "correct horse bathed", false)
            .unwrap();
        assert_eq!(store.account(&first), store.account(&second));
        assert_ne!(store.account(&first), store.account(&other));
        let change = Commit {
            base_revision: 0,
            data: WorkspaceData {
                theme: Some(Theme::Dark),
                ..Default::default()
            },
        };
        assert!(store.commit(&first, Basic, change.clone()).unwrap().0);
        assert_eq!(store.workspace(&second, Basic).unwrap().data, change.data);
        assert_eq!(store.workspace(&other, Basic).unwrap().data.theme, None);
        let retry = store.commit(&first, Basic, change).unwrap();
        assert_eq!((retry.0, retry.1.revision), (true, 1));
        let stale = Commit {
            base_revision: 0,
            data: WorkspaceData {
                theme: Some(Theme::Light),
                ..Default::default()
            },
        };
        let rejected = store.commit(&second, Basic, stale).unwrap();
        assert_eq!((rejected.0, rejected.1.revision), (false, 1));
        store.revoke(&second).unwrap();
        assert_eq!(store.workspace(&second, Basic), Err(Error::Unauthorized));
        assert!(store.workspace(&first, Basic).is_ok());
    }

    #[test]
    fn existing_accounts_keep_their_workspace_when_collections_are_added() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE accounts (
                id TEXT PRIMARY KEY NOT NULL, name TEXT UNIQUE NOT NULL,
                password TEXT NOT NULL, revision INTEGER NOT NULL DEFAULT 0,
                workspace TEXT NOT NULL
            );",
        )
        .unwrap();
        let id = Uuid::new_v4();
        let data = WorkspaceData {
            theme: Some(Theme::Light),
            excluded_applications: Some(vec!["editor".into()]),
            ..Default::default()
        };
        db.execute(
            "INSERT INTO accounts VALUES (?1, 'legacy', '', 42, ?2)",
            params![id.to_string(), serde_json::to_string(&data).unwrap()],
        )
        .unwrap();
        let store = Store::initialize(db).unwrap();
        let db = store.connection().unwrap();
        assert_eq!(trigger_table(Basic).read(&db, id).unwrap(), (42, data));
        assert_eq!(
            trigger_table(Gestures).read(&db, id).unwrap(),
            (0, WorkspaceData::default())
        );
        assert_eq!(WHEELS.read(&db, id).unwrap(), (0, wheels::Data::default()));
    }
}
