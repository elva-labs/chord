//! Account-bound outgoing words in a sealed, atomically replaced no-backup file.
//! Only the independent random key lives in the platform keychain. Removing
//! that key precedes file deletion. Missing either half means no saved words.

use chord_link::{
    account_crypto::{
        envelope::{open_record, seal_record, RecordPlace},
        keyring::{EpochKey, EpochKeys},
        wire::Id,
    },
    account_store::Keychain,
};
#[cfg(unix)]
use std::fs::File;
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};
use zeroize::Zeroizing;

pub const KEY: &str = "phone-outgoing-key-v1";
pub const FILE: &str = "outgoing.sealed";
pub const ASIDE: &str = "outgoing.aside";
const PARTIAL: &str = "outgoing.partial";

#[derive(Clone)]
pub struct Words {
    pub generation: u64,
    account: Id,
    folder: PathBuf,
    chain: Arc<dyn Keychain>,
}

impl Words {
    pub fn new(generation: u64, account: Id, folder: PathBuf, chain: Arc<dyn Keychain>) -> Self {
        Self {
            generation,
            account,
            folder,
            chain,
        }
    }

    fn place(&self) -> RecordPlace<'_> {
        RecordPlace {
            account: &self.account,
            kind: "phone-outgoing",
            id: "words",
            version: 1,
            schema: 1,
        }
    }

    pub(crate) fn key(&self, create: bool) -> Result<Option<EpochKeys>, String> {
        let bytes = match self.chain.get(KEY).map_err(|e| e.to_string())? {
            Some(bytes) => bytes,
            None if create => {
                let mut bytes = Zeroizing::new(vec![0; 32]);
                getrandom::fill(&mut bytes).map_err(|_| "No random bytes for saved words.")?;
                self.chain.set(KEY, &bytes).map_err(|e| e.to_string())?;
                bytes
            }
            None => return Ok(None),
        };
        let mut key = Zeroizing::new(
            <[u8; 32]>::try_from(bytes.as_slice())
                .map_err(|_| "The saved words' key could not be read.")?,
        );
        EpochKeys::from_keys(vec![EpochKey::from_bytes(1, &mut key)])
            .map(Some)
            .map_err(|_| "The saved words' key could not be read.".into())
    }

    pub fn read(&self) -> Result<Option<String>, String> {
        self.read_current()
    }

    /// The words for work beside the app, where there are any. A file that
    /// is not to be opened with the key is left where it is, for the app to
    /// set aside. An error is one of reading, which may work later.
    #[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
    pub fn peek(&self) -> Result<Option<serde_json::Value>, String> {
        let Some(key) = self.key(false)? else {
            return Ok(None);
        };
        let bytes = match fs::read(self.folder.join(FILE)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            bytes => bytes.map_err(|e| e.to_string())?,
        };
        let opened = open_record(&key, &self.place(), &bytes).map(Zeroizing::new);
        Ok(opened
            .ok()
            .and_then(|opened| metadata(std::str::from_utf8(&opened).ok()?)))
    }

    fn read_current(&self) -> Result<Option<String>, String> {
        let Some(key) = self.key(false)? else {
            return Ok(None);
        };
        let bytes = match fs::read(self.folder.join(FILE)) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        let result = (|| {
            let opened = open_record(&key, &self.place(), &bytes)
                .map_err(|_| "The saved words could not be opened.")?;
            let words =
                String::from_utf8(opened).map_err(|_| "The saved words could not be read.")?;
            if !readable(&words) {
                return Err("The saved words have an unreadable format.");
            }
            Ok(Some(words))
        })();
        if result.is_err() {
            self.set_aside()?;
        }
        result.map_err(String::from)
    }

    pub fn write(&self, words: &str) -> Result<(), String> {
        if metadata(words).is_some_and(|value| !images_fit(&value)) {
            return Err("The phone's saved image limit was reached.".into());
        }
        fs::create_dir_all(&self.folder).map_err(|e| e.to_string())?;
        if self.folder.join(FILE).exists() {
            if let Err(error) = self.read_current() {
                if self.folder.join(FILE).exists() {
                    return Err(error);
                }
            }
        }
        let key = self.key(true)?.ok_or("No saved words key.")?;
        let bytes = seal_record(&key, &self.place(), words.as_bytes())
            .map_err(|_| "The words could not be sealed.")?;
        self.replace(&bytes).map_err(|e| e.to_string())
    }

    fn set_aside(&self) -> Result<(), String> {
        fs::rename(self.folder.join(FILE), self.folder.join(ASIDE)).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        File::open(&self.folder)
            .and_then(|folder| folder.sync_all())
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    fn replace(&self, bytes: &[u8]) -> std::io::Result<()> {
        self.replace_with(bytes, |_| Ok(()))
    }

    fn replace_with(
        &self,
        bytes: &[u8],
        checkpoint: impl Fn(u8) -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        self.replace_named(bytes, FILE, checkpoint)
    }

    fn replace_named(
        &self,
        bytes: &[u8],
        name: &str,
        checkpoint: impl Fn(u8) -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        let partial = self.folder.join(if name == ASIDE {
            "outgoing.aside.partial"
        } else {
            PARTIAL
        });
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&partial)?;
        file.write_all(bytes)?;
        checkpoint(1)?;
        file.sync_all()?;
        checkpoint(2)?;
        fs::rename(&partial, self.folder.join(name))?;
        checkpoint(3)?;
        #[cfg(unix)]
        File::open(&self.folder)?.sync_all()?;
        Ok(())
    }
}

pub fn metadata(words: &str) -> Option<serde_json::Value> {
    if let Ok(value) = serde_json::from_str(words) {
        return Some(value);
    }
    // JSON permits unpaired UTF-16 escapes from a webview string. Validation
    // uses replacement characters; the original JSON remains sealed verbatim.
    let mut normalized = String::new();
    let mut chars = words.chars().peekable();
    while let Some(c) = chars.next() {
        normalized.push(c);
        if c != '\\' {
            continue;
        }
        let Some(next) = chars.next() else { break };
        normalized.push(next);
        if next == 'u' {
            let digits: String = chars.by_ref().take(4).collect();
            if u16::from_str_radix(&digits, 16).is_ok_and(|n| (0xd800..=0xdfff).contains(&n)) {
                normalized.push_str("fffd");
            } else {
                normalized.push_str(&digits);
            }
        }
    }
    serde_json::from_str(&normalized).ok()
}

fn images_fit(value: &serde_json::Value) -> bool {
    let mut count = 0;
    let mut bytes = 0;
    for draft in value["boxes"].as_array().into_iter().flatten() {
        let messages = ["unsent", "doubts"]
            .into_iter()
            .flat_map(|key| draft[key].as_array().into_iter().flatten());
        for owner in std::iter::once(draft).chain(messages) {
            for image in owner["images"].as_array().into_iter().flatten() {
                let Some(data) = image["data"].as_str() else {
                    return false;
                };
                count += 1;
                bytes += data.len();
                if count > 12
                    || bytes > 8 * 1024 * 1024
                    || !matches!(
                        image["mediaType"].as_str(),
                        Some("image/png" | "image/jpeg" | "image/gif" | "image/webp")
                    )
                {
                    return false;
                }
            }
        }
    }
    true
}

fn readable(words: &str) -> bool {
    let Some(value) = metadata(words) else {
        return false;
    };
    let optional_bool = |v: &serde_json::Value| v.is_null() || v.is_boolean();
    let optional_string = |v: &serde_json::Value| v.is_null() || v.is_string();
    images_fit(&value)
        && value["version"] == 1
        && value["boxes"].as_array().is_some_and(|boxes| {
            boxes.iter().all(|b| {
                ["machine", "token", "text"]
                    .iter()
                    .all(|k| b[k].is_string())
                    && b["images"].is_array()
                    && optional_bool(&b["missingImages"])
                    && ["unsent", "doubts"].iter().all(|k| {
                        b[k].as_array().is_some_and(|messages| {
                            messages.iter().all(|m| {
                                ["id", "text"].iter().all(|k| m[k].is_string())
                                    && m["images"].is_array()
                                    && m["alike"].is_i64()
                                    && m["doubtful"].is_boolean()
                                    && m["asked"].is_boolean()
                                    && optional_string(&m["error"])
                                    && optional_string(&m["run"])
                                    && optional_string(&m["instance"])
                                    && optional_bool(&m["heldBefore"])
                                    && optional_bool(&m["missingImages"])
                                    && matches!(
                                        m["state"].as_str(),
                                        Some("waiting" | "sending" | "held" | "failed" | "dropped")
                                    )
                            })
                        })
                    })
            })
        })
}

pub fn clear(chain: &dyn Keychain, folder: &Path) -> Result<(), String> {
    chain.delete(KEY).map_err(|e| e.to_string())?;
    for file in [FILE, PARTIAL, ASIDE] {
        match fs::remove_file(folder.join(file)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    crate::mail::clear(folder).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    if folder.exists() {
        File::open(folder)
            .and_then(|folder| folder.sync_all())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chord_link::{account_store::keychain::MemoryKeychain, scratch::Scratch};
    const EMPTY: &str = r#"{"version":1,"boxes":[]}"#;
    fn store(home: &Scratch, chain: &MemoryKeychain, account: u8) -> Words {
        Words::new(
            1,
            Id::from([account; 16]),
            home.path().to_path_buf(),
            Arc::new(chain.clone()),
        )
    }
    #[test]
    fn pictures_share_the_outgoing_budget_and_key() {
        let home = Scratch::new("outgoing-images");
        let chain = MemoryKeychain::default();
        let words = store(&home, &chain, 1);
        let image = serde_json::json!({"mediaType":"image/png","data":"private-picture"});
        let mut draft = serde_json::json!({"version":1,"boxes":[{"machine":"m","token":"s","text":"","images":[image],"unsent":[],"doubts":[]}]});
        let kept = draft.to_string();
        words.write(&kept).unwrap();
        assert!(!fs::read(home.path().join(FILE))
            .unwrap()
            .windows(15)
            .any(|w| w == b"private-picture"));
        draft["boxes"][0]["images"] = serde_json::Value::Array(vec![image; 13]);
        assert!(words.write(&draft.to_string()).is_err());
        draft["boxes"][0]["images"] =
            serde_json::json!([{"mediaType":"image/png","data":"a".repeat(8*1024*1024+1)}]);
        assert!(!images_fit(&draft));
        assert_eq!(store(&home, &chain, 1).read().unwrap(), Some(kept));
        clear(&chain, home.path()).unwrap();
        assert_eq!(words.read().unwrap(), None);
    }

    #[test]
    fn a_peek_tells_words_that_are_not_there_from_words_not_read_now() {
        let home = Scratch::new("outgoing-peek");
        let chain = MemoryKeychain::default();
        let words = store(&home, &chain, 1);
        assert_eq!(words.peek(), Ok(None));
        words.write(EMPTY).unwrap();
        assert!(words.peek().unwrap().unwrap()["boxes"].is_array());
        // Another account's does not open, and stays where it is.
        assert_eq!(store(&home, &chain, 2).peek(), Ok(None));
        assert!(home.path().join(FILE).exists());
        fs::remove_file(home.path().join(FILE)).unwrap();
        assert_eq!(words.peek(), Ok(None));
        fs::create_dir(home.path().join(FILE)).unwrap();
        assert!(words.peek().is_err());
    }

    #[test]
    fn invalid_inner_fields_are_preserved_as_whole_sealed_copies() {
        let good = serde_json::json!({"version":1,"boxes":[{"machine":"m","token":"s","text":"words","images":[],"missingImages":false,"doubts":[],"unsent":[{"id":"id","text":"words","images":[],"state":"held","alike":0,"doubtful":false,"asked":false,"error":null}]}]});
        assert!(readable(&good.to_string()));
        for (pointer, invalid) in [
            ("/boxes/0/missingImages", serde_json::json!({})),
            ("/boxes/0/unsent/0/error", serde_json::json!([])),
            ("/boxes/0/unsent/0/asked", serde_json::json!(0)),
            ("/boxes/0/unsent/0/alike", serde_json::json!(0.5)),
        ] {
            let home = Scratch::new("outgoing-invalid-inner");
            let chain = MemoryKeychain::default();
            let words = store(&home, &chain, 1);
            let mut value = good.clone();
            *value.pointer_mut(pointer).unwrap() = invalid;
            let raw = value.to_string();
            words.write(&raw).unwrap();
            assert!(words.read().is_err());
            let key = words.key(false).unwrap().unwrap();
            assert_eq!(
                open_record(
                    &key,
                    &words.place(),
                    &fs::read(home.path().join(ASIDE)).unwrap()
                )
                .unwrap(),
                raw.as_bytes()
            );
        }
    }

    #[test]
    fn clearing_is_key_first_and_a_refused_key_deletion_keeps_the_file() {
        use chord_link::account_store::KeychainError;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        struct Guard {
            chain: MemoryKeychain,
            folder: PathBuf,
            refuse: AtomicBool,
            made: AtomicUsize,
        }
        impl Keychain for Guard {
            fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, KeychainError> {
                self.chain.get(name)
            }
            fn set(&self, name: &str, value: &[u8]) -> Result<(), KeychainError> {
                assert_eq!(name, KEY, "word saves only create the independent key");
                self.made.fetch_add(1, Ordering::SeqCst);
                self.chain.set(name, value)
            }
            fn delete(&self, name: &str) -> Result<(), KeychainError> {
                if name == KEY {
                    assert!(
                        self.folder.join(FILE).exists(),
                        "key deletion precedes file deletion"
                    );
                    if self.refuse.load(Ordering::SeqCst) {
                        return Err(KeychainError::Failed("deletion not confirmed".into()));
                    }
                }
                self.chain.delete(name)
            }
            fn item_limit(&self) -> usize {
                usize::MAX
            }
        }
        let home = Scratch::new("outgoing-key-first");
        let chain = Arc::new(Guard {
            chain: MemoryKeychain::default(),
            folder: home.path().to_path_buf(),
            refuse: AtomicBool::new(true),
            made: AtomicUsize::new(0),
        });
        let words = Words::new(
            1,
            Id::from([1; 16]),
            home.path().to_path_buf(),
            chain.clone(),
        );
        words.write(EMPTY).unwrap();
        words.write(EMPTY).unwrap();
        assert_eq!(chain.made.load(Ordering::SeqCst), 1);
        assert!(clear(chain.as_ref(), home.path()).is_err());
        assert_eq!(words.read().unwrap().as_deref(), Some(EMPTY));
        chain.refuse.store(false, Ordering::SeqCst);
        clear(chain.as_ref(), home.path()).unwrap();
        assert!(chain.get(KEY).unwrap().is_none());
        assert!(!home.path().join(FILE).exists());
    }

    #[test]
    fn restart_uses_one_separate_key_and_only_ciphertext_reaches_the_file() {
        let home = Scratch::new("outgoing-restart");
        let chain = MemoryKeychain::default();
        let first = store(&home, &chain, 1);
        first.write(EMPTY).unwrap();
        let key = chain.get(KEY).unwrap().unwrap();
        first.write(EMPTY).unwrap();
        assert_eq!(*key, *chain.get(KEY).unwrap().unwrap());
        assert_eq!(key.len(), 32);
        let bytes = fs::read(home.path().join(FILE)).unwrap();
        assert!(!bytes
            .windows(EMPTY.len())
            .any(|part| part == EMPTY.as_bytes()));
        assert_eq!(
            store(&home, &chain, 1).read().unwrap().as_deref(),
            Some(EMPTY)
        );
        assert!(chain.get("phone-outbox-v1").unwrap().is_none());
    }
    #[test]
    fn account_and_purpose_are_bound_and_the_latest_bad_copy_is_kept() {
        let home = Scratch::new("outgoing-account");
        let chain = MemoryKeychain::default();
        let first = store(&home, &chain, 1);
        first.write(EMPTY).unwrap();
        let original = fs::read(home.path().join(FILE)).unwrap();
        let other = store(&home, &chain, 2);
        assert!(other.read().is_err());
        assert_eq!(fs::read(home.path().join(ASIDE)).unwrap(), original);
        assert!(!home.path().join(FILE).exists());
        other.write(EMPTY).unwrap();
        let key = other.key(false).unwrap().unwrap();
        let wrong = RecordPlace {
            kind: "another-purpose",
            ..other.place()
        };
        assert!(open_record(&key, &wrong, &fs::read(home.path().join(FILE)).unwrap()).is_err());
        fs::write(home.path().join(FILE), b"broken").unwrap();
        assert!(other.read().is_err());
        assert_eq!(fs::read(home.path().join(ASIDE)).unwrap(), b"broken");
    }
    #[test]
    fn missing_key_or_file_is_empty_and_a_partial_write_is_never_read() {
        let home = Scratch::new("outgoing-missing");
        let chain = MemoryKeychain::default();
        let first = store(&home, &chain, 1);
        first.write(EMPTY).unwrap();
        chain.delete(KEY).unwrap();
        assert!(first.read().unwrap().is_none());
        first.write(EMPTY).unwrap();
        fs::remove_file(home.path().join(FILE)).unwrap();
        assert!(first.read().unwrap().is_none());
        fs::write(home.path().join(PARTIAL), b"unfinished").unwrap();
        assert!(first.read().unwrap().is_none());
        first.write(EMPTY).unwrap();
        assert_eq!(first.read().unwrap().as_deref(), Some(EMPTY));
        clear(&chain, home.path()).unwrap();
        assert!(chain.get(KEY).unwrap().is_none());
        for name in [FILE, PARTIAL, ASIDE] {
            assert!(!home.path().join(name).exists());
        }
    }
    #[test]
    fn interrupted_saves_leave_a_complete_old_or_new_file_and_report_failure() {
        for stage in [1, 2, 3] {
            let home = Scratch::new("outgoing-interrupted");
            let chain = MemoryKeychain::default();
            let first = store(&home, &chain, 1);
            first.write(EMPTY).unwrap();
            let old = fs::read(home.path().join(FILE)).unwrap();
            let key = first.key(false).unwrap().unwrap();
            let new = seal_record(&key, &first.place(), EMPTY.as_bytes()).unwrap();
            assert!(first
                .replace_with(&new, |at| if at == stage {
                    Err(std::io::Error::other("save not confirmed"))
                } else {
                    Ok(())
                })
                .is_err());
            let actual = fs::read(home.path().join(FILE)).unwrap();
            assert_eq!(actual, if stage == 3 { new } else { old });
            assert_eq!(first.read().unwrap().as_deref(), Some(EMPTY));
        }
    }
    #[test]
    fn newer_and_malformed_inner_records_are_kept_aside_without_blocking_a_new_save() {
        for text in [
            r#"{"version":2,"boxes":[]}"#,
            r#"{"version":1,"boxes":[{}]}"#,
        ] {
            let home = Scratch::new("outgoing-newer");
            let chain = MemoryKeychain::default();
            let first = store(&home, &chain, 1);
            first.write(text).unwrap();
            assert!(first.read().is_err());
            assert!(home.path().join(ASIDE).is_file());
            first.write(EMPTY).unwrap();
            assert_eq!(first.read().unwrap().as_deref(), Some(EMPTY));
        }
    }

    #[test]
    fn review_a_key_that_cannot_be_read_for_a_moment_costs_no_words() {
        use chord_link::account_store::KeychainError;
        let home = Scratch::new("review-transient");
        let chain = MemoryKeychain::default();
        let words = store(&home, &chain, 1);
        words.write(EMPTY).unwrap();
        chain.refuse_item(KEY, Some(KeychainError::Failed("busy".into())));
        assert!(words.read().is_err());
        chain.refuse_item(KEY, None);
        assert_eq!(words.read().unwrap().as_deref(), Some(EMPTY));
    }
    #[test]
    fn review_saving_goes_on_after_a_second_unreadable_copy() {
        let home = Scratch::new("review-second");
        let chain = MemoryKeychain::default();
        let words = store(&home, &chain, 1);
        for _ in 0..2 {
            words.write(r#"{"version":2,"boxes":[]}"#).unwrap();
            let _ = words.read();
        }
        words.write(EMPTY).unwrap();
    }
    #[test]
    fn a_surrogate_draft_preserves_original_json_and_session_metadata() {
        let home = Scratch::new("surrogate-words");
        let chain = MemoryKeychain::default();
        let words = store(&home, &chain, 1);
        let original = r#"{"version":1,"boxes":[{"machine":"m","token":"s","text":"a\ud83d","images":[],"unsent":[],"doubts":[]}]}"#;
        words.write(original).unwrap();
        let read = words.read().unwrap().unwrap();
        assert_eq!(read, original);
        let parsed = metadata(&read).unwrap();
        assert_eq!(parsed["boxes"][0]["machine"], "m");
        assert_eq!(parsed["boxes"][0]["token"], "s");
    }

    #[test]
    fn review_a_lone_surrogate_is_readable() {
        assert!(readable(r#"{"version":1,"boxes":[{"machine":"m","token":"s","text":"a\\ud83d","images":[],"unsent":[],"doubts":[]}]}"#.replace("\\\\","\\").as_str()));
    }
}
