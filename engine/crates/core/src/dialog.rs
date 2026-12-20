// File dialogs opened through the osascript, zenity and kdialog stand-ins (picker.rs), waiting for the test to answer.
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::events::ClientId;
use crate::raster::DialogView;

// How choose() plays in a video: the chosen rows light up, then the accept button is pressed, then the dialog closes.
const HIGHLIGHT: Duration = Duration::from_millis(250);
const PRESS: Duration = Duration::from_millis(550);
const CLOSE: Duration = Duration::from_millis(750);
const CANCEL_CLOSE: Duration = Duration::from_millis(250);
const MAX_ENTRIES: usize = 1000;

pub struct Answer {
    // None cancels.
    pub paths: Option<Vec<String>>,
    started: Instant,
    pub by: Option<(ClientId, Value)>,
}

pub struct Dialog {
    pub id: u64,
    // The stand-in's connection and the id of its request, answered when the dialog closes.
    pub shim: (ClientId, Value),
    pub folder: bool,
    tool: String,
    types: Vec<String>,
    multiple: bool,
    prompt: Option<String>,
    home: PathBuf,
    shown: PathBuf,
    entries: Arc<Vec<(String, bool, bool)>>,
    selected: Vec<usize>,
    pub answer: Option<Answer>,
    pub drawn_step: u8,
}

pub fn strings(value: Option<&Value>) -> Vec<String> {
    value.and_then(Value::as_array).map(|list| list.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

impl Dialog {
    pub fn open(id: u64, shim: (ClientId, Value), request: &Value) -> Result<Dialog, String> {
        let text = |key: &str| request.get(key).and_then(Value::as_str).map(str::to_string);
        let tool = text("tool").filter(|t| matches!(t.as_str(), "osascript" | "zenity" | "kdialog"));
        // fixme: placeholder copy
        let tool = tool.ok_or("a file dialog needs a tool: osascript, zenity or kdialog")?;
        let home = text("home").map(PathBuf::from).filter(|h| h.is_dir()).unwrap_or_else(|| PathBuf::from("/"));
        let shown = text("location").map(PathBuf::from).filter(|l| l.is_absolute() && l.is_dir()).unwrap_or_else(|| home.clone());
        let mut dialog = Dialog {
            id,
            shim,
            folder: text("kind").as_deref() == Some("folder"),
            tool,
            types: strings(request.get("types")),
            multiple: request.get("multiple").and_then(Value::as_bool).unwrap_or(false),
            prompt: text("prompt"),
            home,
            shown: PathBuf::new(),
            entries: Default::default(),
            selected: Vec::new(),
            answer: None,
            drawn_step: 0,
        };
        dialog.browse(&shown, &[]);
        Ok(dialog)
    }

    pub fn json(&self) -> Value {
        json!({
            "id": self.id,
            "kind": if self.folder { "folder" } else { "open" },
            "tool": self.tool,
            "types": self.types,
            "multiple": self.multiple,
            "prompt": self.prompt,
            "folder": self.shown.to_string_lossy(),
        })
    }

    // fixme: placeholder copy
    pub fn check(&self, paths: &[String]) -> Result<(), String> {
        if paths.is_empty() {
            return Err("choose needs at least one path; use cancel() to close the dialog without one".into());
        }
        if paths.len() > 1 && !self.multiple {
            return Err(format!("this file dialog takes one path (it was not opened for multiple selections), got {}", paths.len()));
        }
        for path in paths {
            if !Path::new(path).is_absolute() {
                return Err(format!("{path} is not an absolute path"));
            }
            let meta = std::fs::metadata(path).map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => format!("{path}: no such file or folder"),
                _ => format!("{path}: {e}"),
            })?;
            if self.folder && !meta.is_dir() {
                return Err(format!("{path} is not a folder; this dialog chooses folders"));
            }
            if !self.folder && meta.is_dir() {
                return Err(format!("{path} is a folder; this dialog chooses files"));
            }
        }
        Ok(())
    }

    fn browse(&mut self, folder: &Path, chosen: &[String]) {
        let names: Vec<&str> = chosen.iter().filter_map(|c| Path::new(c).file_name()?.to_str()).collect();
        let mut entries: Vec<(String, bool, bool)> = std::fs::read_dir(folder)
            .map(|list| {
                list.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|name| !name.starts_with('.') || names.contains(&name.as_str()))
                    .take(MAX_ENTRIES)
                    .map(|name| {
                        let dir = folder.join(&name).is_dir();
                        (name, dir, dir || !self.folder)
                    })
                    .collect()
            })
            .unwrap_or_default();
        for name in &names {
            if !entries.iter().any(|(n, ..)| n == name) {
                entries.push((name.to_string(), self.folder, true));
            }
        }
        entries.sort_by_key(|(name, ..)| name.to_lowercase());
        self.selected = entries.iter().enumerate().filter(|(_, (name, ..))| names.contains(&name.as_str())).map(|(i, _)| i).collect();
        self.shown = folder.to_path_buf();
        self.entries = Arc::new(entries);
    }

    pub fn start(&mut self, paths: Option<Vec<String>>, by: (ClientId, Value), now: Instant) {
        if let Some(first) = paths.as_ref().and_then(|p| p.first()) {
            let folder = Path::new(first).parent().unwrap_or(Path::new("/")).to_path_buf();
            let chosen = paths.clone().unwrap_or_default();
            self.browse(&folder, &chosen);
            // Rows light up only after the folder is shown.
            self.selected.clear();
        }
        self.answer = Some(Answer { paths, started: now, by: Some(by) });
    }

    // Where the answer's animation is: 0 showing, 1 rows highlighted, 2 button pressed, 3 closed.
    pub fn step(&self, now: Instant) -> u8 {
        let Some(answer) = &self.answer else { return 0 };
        let elapsed = now.duration_since(answer.started);
        match answer.paths {
            None => if elapsed >= CANCEL_CLOSE { 3 } else { 2 },
            Some(_) if elapsed >= CLOSE => 3,
            Some(_) if elapsed >= PRESS => 2,
            Some(_) if elapsed >= HIGHLIGHT => 1,
            Some(_) => 0,
        }
    }

    pub fn next_step(&self) -> Option<Instant> {
        let answer = self.answer.as_ref()?;
        let elapsed = answer.started.elapsed();
        let steps: &[Duration] = if answer.paths.is_some() { &[HIGHLIGHT, PRESS, CLOSE] } else { &[CANCEL_CLOSE] };
        Some(answer.started + steps.iter().copied().find(|s| *s > elapsed).unwrap_or(Duration::ZERO))
    }

    pub fn view(&self, now: Instant, dark: bool) -> DialogView {
        let mac = self.tool == "osascript";
        let step = self.step(now);
        let chosen: Vec<&str> = self.answer.as_ref().and_then(|a| a.paths.as_ref()).map(|p| p.iter().filter_map(|c| Path::new(c).file_name()?.to_str()).collect()).unwrap_or_default();
        let selected = if step >= 1 { self.entries.iter().enumerate().filter(|(_, (n, ..))| chosen.contains(&n.as_str())).map(|(i, _)| i).collect() } else { self.selected.clone() };
        let home_name = self.home.file_name().map_or("Home".into(), |n| n.to_string_lossy().into_owned());
        let mut places: Vec<(String, PathBuf)> = ["Desktop", "Documents", "Downloads"].iter().map(|n| (n.to_string(), self.home.join(n))).collect();
        if mac {
            places.push((home_name, self.home.clone()));
        } else {
            places.insert(0, ("Home".into(), self.home.clone()));
        }
        let title = match (&self.prompt, self.tool.as_str(), self.folder) {
            (Some(prompt), ..) => prompt.clone(),
            (None, "osascript", _) => String::new(),
            (None, "kdialog", _) => "KDialog".into(),
            (None, _, false) => "Select a File".into(),
            (None, _, true) => "Select a Folder".into(),
        };
        let mut path: Vec<String> = self.shown.components().filter_map(|c| c.as_os_str().to_str()).filter(|c| *c != "/").map(str::to_string).collect();
        if path.is_empty() {
            path.push("/".into());
        }
        DialogView {
            mac,
            dark,
            title,
            accept: match (mac, self.folder) {
                (true, _) => "Choose",
                (false, false) => "Open",
                (false, true) => "Select",
            },
            path,
            places: places.into_iter().map(|(name, at)| (name, at == self.shown)).collect(),
            entries: self.entries.clone(),
            selected,
            pressed: match step {
                2 | 3 => Some(self.answer.as_ref().is_some_and(|a| a.paths.is_some())),
                _ => None,
            },
        }
    }
}

#[derive(Default)]
pub struct Dialogs {
    pub list: VecDeque<Dialog>,
    opened: u64,
    // File dialogs the stand-in refused (picker.rs), numbered with the open ones so waits see them in order.
    refused: VecDeque<(u64, String)>,
}

impl Dialogs {
    pub fn open(&mut self, shim: (ClientId, Value), request: &Value) -> Result<(), String> {
        self.opened += 1;
        self.list.push_back(Dialog::open(self.opened, shim, request)?);
        Ok(())
    }

    pub fn refuse(&mut self, error: String) {
        self.opened += 1;
        self.refused.push_back((self.opened, error));
    }

    // The error of the oldest refused dialog when it is older than every dialog waiting for an answer, taken.
    pub fn take_refusal(&mut self) -> Option<String> {
        let waiting = self.list.iter().find(|d| d.answer.is_none()).map(|d| d.id);
        match (waiting, self.refused.front()) {
            (Some(waiting), Some((refused, _))) if waiting < *refused => None,
            _ => self.refused.pop_front().map(|(_, error)| error),
        }
    }

    // The oldest dialog waiting for an answer, or the error of an older refused one, which this takes.
    pub fn next(&mut self) -> Option<Result<Value, String>> {
        if let Some(error) = self.take_refusal() {
            return Some(Err(error));
        }
        self.list.iter().find(|d| d.answer.is_none()).map(|d| Ok(d.json()))
    }

    // The one being answered is drawn, else the oldest.
    pub fn shown(&self) -> Option<&Dialog> {
        self.list.iter().find(|d| d.answer.is_some()).or(self.list.front())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tt-dialog-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Fonts")).unwrap();
        for file in ["b.ttf", "A.otf", ".hidden"] {
            std::fs::write(dir.join("Fonts").join(file), "").unwrap();
        }
        dir
    }

    #[test]
    fn a_dialog_shows_its_location_and_checks_what_is_chosen() {
        let dir = temp("check");
        let fonts = dir.join("Fonts");
        let request = json!({ "tool": "zenity", "kind": "open", "location": fonts, "home": dir, "types": ["*.ttf"], "prompt": "Pick" });
        let dialog = Dialog::open(1, (5, json!(1)), &request).unwrap();
        assert_eq!(dialog.json(), json!({ "id": 1, "kind": "open", "tool": "zenity", "types": ["*.ttf"], "multiple": false, "prompt": "Pick", "folder": fonts }));
        let names: Vec<&str> = dialog.entries.iter().map(|(n, ..)| n.as_str()).collect();
        assert_eq!(names, ["A.otf", "b.ttf"]);
        let path = |name: &str| fonts.join(name).to_string_lossy().into_owned();
        assert!(dialog.check(&[path("b.ttf")]).is_ok());
        assert!(dialog.check(&[]).unwrap_err().contains("at least one"));
        assert!(dialog.check(&[path("b.ttf"), path("A.otf")]).unwrap_err().contains("takes one path"));
        assert!(dialog.check(&[path("nope.ttf")]).unwrap_err().contains("no such file or folder"));
        assert!(dialog.check(&[fonts.to_string_lossy().into()]).unwrap_err().contains("is a folder"));
        assert!(dialog.check(&["b.ttf".into()]).unwrap_err().contains("absolute"));
        let folder = Dialog::open(2, (5, json!(1)), &json!({ "tool": "kdialog", "kind": "folder", "home": dir })).unwrap();
        assert_eq!(folder.shown, dir);
        assert!(folder.check(&[path("b.ttf")]).unwrap_err().contains("not a folder"));
        assert!(folder.check(&[fonts.to_string_lossy().into()]).is_ok());
        assert!(Dialog::open(3, (5, json!(1)), &json!({ "tool": "explorer" })).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn choosing_shows_the_folder_then_highlights_then_presses_then_closes() {
        let dir = temp("steps");
        let mut dialog = Dialog::open(1, (5, json!(1)), &json!({ "tool": "osascript", "kind": "open", "home": dir, "multiple": true })).unwrap();
        let now = Instant::now();
        let chosen = vec![dir.join("Fonts/.hidden").to_string_lossy().into_owned(), dir.join("Fonts/b.ttf").to_string_lossy().into_owned()];
        dialog.start(Some(chosen), (6, json!(2)), now);
        assert_eq!(dialog.shown, dir.join("Fonts"));
        let view = |at: u64| dialog.view(now + Duration::from_millis(at), true);
        assert_eq!((view(0).selected, view(0).pressed), (vec![], None));
        assert_eq!((view(300).selected, view(300).pressed), (vec![0, 2], None));
        assert_eq!(view(600).pressed, Some(true));
        assert_eq!(dialog.step(now + CLOSE), 3);
        assert_eq!(view(0).accept, "Choose");
        assert_eq!(view(0).places.last().map(|p| p.1), Some(false));
        dialog.start(None, (6, json!(3)), now);
        assert_eq!(dialog.view(now, true).pressed, Some(false));
        assert_eq!(dialog.step(now + CANCEL_CLOSE), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
