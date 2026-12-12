use crate::grammar::Pos;
use crate::kana::is_single_mora_hiragana;
use crate::lexicon::LexEntry;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::SystemTime;

#[derive(Debug, Clone, Default)]
pub struct UserHistory {
    /// What the user chose over JIME's first suggestion: reading → surface → times.
    pub selections: HashMap<String, HashMap<String, u32>>,
    /// Counts from JIME 0.1.0, which recorded every committed segment, chosen or not.
    /// Kept in the file but unused: they made everyday words cheap enough to split
    /// others (今日+会 for 教会).
    pub selections_v1: HashMap<String, HashMap<String, u32>>,
    /// Loaded from and saved to `dictionary.toml`, not the history file.
    pub custom_words: Vec<CustomWord>,
}

/// Version of the history file: 2 since `selections` holds only what the user chose.
const HISTORY_VERSION: u32 = 2;

type Selections = HashMap<String, HashMap<String, u32>>;

#[derive(Deserialize, Default)]
struct HistoryFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    selections: Selections,
    #[serde(default)]
    selections_v1: Selections,
}

#[derive(Serialize)]
struct HistoryFileRef<'a> {
    version: u32,
    selections: &'a Selections,
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    selections_v1: &'a Selections,
}

/// Learning history and custom words shared by every input session in a process.
///
/// fcitx5 creates one session per input field. Sharing one store means every app
/// learns from the others, and a save never overwrites another session's data.
pub struct HistoryStore {
    state: Mutex<UserHistory>,
    history_path: Option<PathBuf>,
    dict_path: Option<PathBuf>,
    dict_modified: Mutex<Option<SystemTime>>,
}

impl HistoryStore {
    /// The process-wide store backed by the user's history and dictionary files.
    pub fn shared() -> Arc<HistoryStore> {
        if cfg!(test) {
            return Self::in_memory();
        }
        static SHARED: OnceLock<Arc<HistoryStore>> = OnceLock::new();
        SHARED
            .get_or_init(|| {
                Arc::new(Self::open(
                    UserHistory::history_path(),
                    UserHistory::dict_path(),
                ))
            })
            .clone()
    }

    pub fn in_memory() -> Arc<HistoryStore> {
        Arc::new(Self::open(None, None))
    }

    pub fn open(history_path: Option<PathBuf>, dict_path: Option<PathBuf>) -> Self {
        let state = UserHistory::load_from_paths(history_path.as_deref(), dict_path.as_deref());
        let dict_modified = dict_path.as_deref().and_then(modified_time);
        Self {
            state: Mutex::new(state),
            history_path,
            dict_path,
            dict_modified: Mutex::new(dict_modified),
        }
    }

    /// Locks the store, first picking up custom words changed on disk since the
    /// last call (for example by `jime dict add` while fcitx5 is running).
    pub fn lock(&self) -> MutexGuard<'_, UserHistory> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(path) = &self.dict_path {
            let current = modified_time(path);
            let mut seen = self
                .dict_modified
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if current != *seen {
                *seen = current;
                state.custom_words = UserHistory::load_from_paths(None, Some(path)).custom_words;
            }
        }
        state
    }

    pub fn save(&self) {
        self.lock().save_history_to(self.history_path.as_deref());
    }
}

fn modified_time(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CustomWord {
    pub reading: String,
    pub surface: String,
    pub pos: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct DictFile {
    #[serde(default)]
    words: Vec<CustomWord>,
}

impl UserHistory {
    pub fn history_path() -> Option<PathBuf> {
        if cfg!(test) {
            return None;
        }
        dirs::data_local_dir().map(|d| d.join("jime").join("history.json"))
    }

    pub fn dict_path() -> Option<PathBuf> {
        if cfg!(test) {
            return None;
        }
        dirs::config_dir().map(|d| d.join("jime").join("dictionary.toml"))
    }

    pub fn load() -> Self {
        let hp = Self::history_path();
        let dp = Self::dict_path();
        Self::load_from_paths(hp.as_deref(), dp.as_deref())
    }

    pub fn load_from_paths(history_path: Option<&Path>, dict_path: Option<&Path>) -> Self {
        let mut hist = Self::default();
        if let Some(p) = history_path {
            if let Ok(data) = fs::read_to_string(p) {
                if let Ok(parsed) = serde_json::from_str::<HistoryFile>(&data) {
                    if parsed.version < HISTORY_VERSION {
                        hist.selections_v1 = parsed.selections;
                    } else {
                        hist.selections = parsed.selections;
                        hist.selections_v1 = parsed.selections_v1;
                    }
                }
            }
        }
        if let Some(p) = dict_path {
            if let Ok(data) = fs::read_to_string(p) {
                if let Ok(parsed) = toml::from_str::<DictFile>(&data) {
                    hist.custom_words = parsed.words;
                }
            }
        }
        hist
    }

    pub fn save(&self) {
        let hp = Self::history_path();
        self.save_history_to(hp.as_deref());
    }

    /// The history records what the user has typed, so it is kept private (0600, dir 0700).
    pub fn save_history_to(&self, history_path: Option<&Path>) {
        if let Some(p) = history_path {
            if let Some(parent) = p.parent() {
                let _ = fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(parent);
            }
            let file = HistoryFileRef {
                version: HISTORY_VERSION,
                selections: &self.selections,
                selections_v1: &self.selections_v1,
            };
            if let Ok(json) = serde_json::to_string(&file) {
                let tmp = p.with_extension("json.tmp");
                let _ = fs::remove_file(&tmp);
                let written = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(&tmp)
                    .and_then(|mut f| f.write_all(json.as_bytes()));
                if written.is_ok() {
                    let _ = fs::rename(&tmp, p);
                }
            }
        }
    }

    pub fn save_dict(&self) {
        let dp = Self::dict_path();
        self.save_dict_to(dp.as_deref());
    }

    pub fn save_dict_to(&self, dict_path: Option<&Path>) {
        if let Some(p) = dict_path {
            if let Some(parent) = p.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let file = DictFile {
                words: self.custom_words.clone(),
            };
            if let Ok(s) = toml::to_string_pretty(&file) {
                let tmp = p.with_extension("toml.tmp");
                if fs::write(&tmp, s).is_ok() {
                    let _ = fs::rename(&tmp, p);
                }
            }
        }
    }

    pub fn record_selection(&mut self, reading: &str, surface: &str) {
        if reading.is_empty() || surface.is_empty() {
            return;
        }
        if is_single_mora_hiragana(reading) && surface.chars().count() > 1 {
            return;
        }
        let map = self.selections.entry(reading.to_string()).or_default();
        let count = map.entry(surface.to_string()).or_insert(0);
        *count = count.saturating_add(1);
    }

    /// Records a segment the user chose. If it ends in kana that stayed kana
    /// (拓海さん, 汽車で), the leading word (拓海 for たくみ) is recorded too, because
    /// conversion scores words, not segments.
    pub fn record_segment(&mut self, reading: &str, surface: &str) {
        self.record_selection(reading, surface);
        let shared_tail: usize = reading
            .chars()
            .rev()
            .zip(surface.chars().rev())
            .take_while(|(r, s)| r == s)
            .map(|(r, _)| r.len_utf8())
            .sum();
        if shared_tail == 0 {
            return;
        }
        let head_reading = &reading[..reading.len() - shared_tail];
        let head_surface = &surface[..surface.len() - shared_tail];
        if !head_reading.is_empty() && !head_surface.is_empty() && head_reading != head_surface {
            self.record_selection(head_reading, head_surface);
        }
    }

    /// Surfaces the user has picked for `reading`, with pick counts. Single kana
    /// are excluded so one-off picks can't take over particles.
    pub fn learned_surfaces(&self, reading: &str) -> Option<&HashMap<String, u32>> {
        if is_single_mora_hiragana(reading) {
            return None;
        }
        self.selections.get(reading).filter(|m| !m.is_empty())
    }

    pub fn add_custom_word(&mut self, reading: &str, surface: &str, pos: &str) {
        self.custom_words
            .retain(|w| !(w.reading == reading && w.surface == surface));
        self.custom_words.push(CustomWord {
            reading: reading.to_string(),
            surface: surface.to_string(),
            pos: pos.to_string(),
        });
        self.save_dict();
    }

    pub fn remove_custom_word(&mut self, reading: &str, surface: &str) -> bool {
        let before = self.custom_words.len();
        self.custom_words
            .retain(|w| !(w.reading == reading && w.surface == surface));
        let changed = self.custom_words.len() != before;
        if changed {
            self.save_dict();
        }
        changed
    }

    pub fn selection_bonus(&self, reading: &str, surface: &str) -> i32 {
        if is_single_mora_hiragana(reading) {
            return 0;
        }
        if let Some(map) = self.selections.get(reading) {
            if let Some(&count) = map.get(surface) {
                let capped = count.min(10) as i32;
                return -(capped * 45);
            }
        }
        0
    }

    pub fn custom_entries_for(&self, reading: &str) -> Vec<LexEntry> {
        let mut out = Vec::new();
        for w in &self.custom_words {
            if w.reading == reading {
                let pos = match w.pos.as_str() {
                    "sahen" | "サ変" => Pos::NounSahen,
                    "proper" | "固有名詞" => Pos::ProperNoun,
                    "adverb" | "副詞" => Pos::Adverb,
                    _ => Pos::Noun,
                };
                out.push(LexEntry {
                    reading: w.reading.clone(),
                    surface: w.surface.clone(),
                    lemma: w.surface.clone(),
                    pos,
                    cost: 30,
                    band: crate::lexicon::cost_band(30),
                });
            }
        }
        out
    }
}
