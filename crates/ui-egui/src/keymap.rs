//! Typage: keyboard shortcuts the person chooses. Every registered command can be given a key
//! (Help ▸ Keyboard shortcuts), a default one changed or removed, and all of it put back. The
//! choices are kept with the other settings; a command without a choice keeps its default.

use std::collections::BTreeMap;
use std::sync::Arc;

use egui::{Key, Modifiers};
use pdfcraft_engine::commands::{self, COMMANDS, CommandSpec, Shortcut};

/// One key with its modifiers. `command` is ⌘ on macOS and Ctrl elsewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Binding {
    pub command: bool,
    pub shift: bool,
    pub alt: bool,
    /// ⌃ on macOS (beside ⌘); unused elsewhere.
    pub mac_ctrl: bool,
    pub key: Key,
}

impl Binding {
    /// A registered default, when egui knows its key.
    pub fn from_shortcut(s: Shortcut) -> Option<Self> {
        Some(Self { command: s.command, shift: s.shift, alt: false, mac_ctrl: s.mac_ctrl, key: Key::from_name(s.key)? })
    }

    /// The key pressed in `modifiers`, as a binding: Ctrl (⌘ on macOS) is the command key.
    pub fn pressed(key: Key, m: Modifiers, mac: bool) -> Self {
        let command = if mac { m.mac_cmd || m.command } else { m.ctrl || m.command };
        Self { command, shift: m.shift, alt: m.alt, mac_ctrl: mac && m.ctrl, key }
    }

    /// No Ctrl, ⌘ or Alt: a key that typing would also send.
    pub fn plain(self) -> bool {
        !self.command && !self.alt && !self.mac_ctrl
    }

    /// How many modifiers it has (more specific bindings are matched first).
    pub fn modifier_count(self) -> usize {
        usize::from(self.command) + usize::from(self.shift) + usize::from(self.alt) + usize::from(self.mac_ctrl)
    }

    /// The modifiers egui matches it with.
    pub fn modifiers(self) -> Modifiers {
        let mut m = Modifiers::NONE;
        if self.command {
            m |= Modifiers::COMMAND;
        }
        if self.shift {
            m |= Modifiers::SHIFT;
        }
        if self.alt {
            m |= Modifiers::ALT;
        }
        if self.mac_ctrl {
            m |= Modifiers::CTRL;
        }
        m
    }

    /// How it is written in menus and lists: `Ctrl+Shift+T`, `⌥⇧⌘T` on macOS, translated key names.
    pub fn label(self, ctx: &egui::Context) -> String {
        let shortcut = Shortcut { command: self.command, shift: self.shift, mac_ctrl: self.mac_ctrl, key: self.key.symbol_or_name() };
        let base = crate::commands::shortcut_label(ctx, shortcut);
        if !self.alt {
            return base;
        }
        if crate::commands::mac_shortcuts(ctx) {
            format!("⌥{base}")
        } else {
            let alt = crate::i18n::key_name("Alt");
            // Alt after Ctrl and Shift, before the key: `Ctrl+Alt+T`.
            match base.rsplit_once('+') {
                Some((mods, key)) if !key.is_empty() => format!("{mods}+{alt}+{key}"),
                _ => format!("{alt}+{base}"),
            }
        }
    }

    /// How it is written without a translated key name (automation, notices made without a
    /// context): `Ctrl+Alt+T`, `⌥⌘T` on macOS.
    pub fn plain_label(self, mac: bool) -> String {
        let base = Shortcut { command: self.command, shift: self.shift, mac_ctrl: self.mac_ctrl, key: self.key.symbol_or_name() }.label(mac);
        match (self.alt, mac) {
            (false, _) => base,
            (true, true) => format!("⌥{base}"),
            (true, false) => match base.rsplit_once('+') {
                Some((mods, key)) if !key.is_empty() => format!("{mods}+Alt+{key}"),
                _ => format!("Alt+{base}"),
            },
        }
    }

    /// The form kept in the settings, the same on every platform: `cmd+shift+alt+T`.
    pub fn to_text(self) -> String {
        let mut parts = Vec::new();
        if self.command {
            parts.push("cmd");
        }
        if self.mac_ctrl {
            parts.push("ctrl");
        }
        if self.shift {
            parts.push("shift");
        }
        if self.alt {
            parts.push("alt");
        }
        parts.push(self.key.name());
        parts.join("+")
    }

    /// A binding written by [`Binding::to_text`]; anything else is refused (settings are untrusted).
    pub fn parse(text: &str) -> Option<Self> {
        if text.len() > 40 {
            return None;
        }
        // The plus key is written `Plus` (egui's name), so `+` only ever separates.
        let (mods, key) = text.rsplit_once('+').unwrap_or(("", text));
        if key.is_empty() {
            return None;
        }
        let mut b = Self { command: false, shift: false, alt: false, mac_ctrl: false, key: Key::from_name(key)? };
        for m in mods.split('+').filter(|m| !m.is_empty()) {
            let slot = match m {
                "cmd" => &mut b.command,
                "ctrl" => &mut b.mac_ctrl,
                "shift" => &mut b.shift,
                "alt" => &mut b.alt,
                _ => return None,
            };
            if std::mem::replace(slot, true) {
                return None;
            }
        }
        Some(b)
    }
}

/// Keys a binding may not take: Escape closes things, Tab moves the keyboard between controls,
/// Enter and Space press the button that has it.
pub fn reserved(b: Binding) -> bool {
    b.plain() && matches!(b.key, Key::Escape | Key::Tab | Key::Enter | Key::Space | Key::Backspace)
        || (b.key == Key::Tab && !b.command && !b.alt)
}

/// The person's changes to the default shortcuts: a command's own key, or `None` for none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Keymap {
    changed: BTreeMap<&'static str, Option<Binding>>,
}

impl Keymap {
    /// The key that runs `spec` here: the person's choice, else its default.
    pub fn binding(&self, spec: &CommandSpec, mac: bool) -> Option<Binding> {
        match self.changed.get(spec.id) {
            Some(choice) => *choice,
            None => spec.shortcut_for(mac).and_then(Binding::from_shortcut),
        }
    }

    /// [`Keymap::binding`] by command id.
    pub fn binding_of(&self, id: &str, mac: bool) -> Option<Binding> {
        commands::command(id).and_then(|spec| self.binding(spec, mac))
    }

    /// Whether the person changed `id`'s key.
    pub fn is_changed(&self, id: &str) -> bool {
        self.changed.contains_key(id)
    }

    /// Give `id` the key `b` (`None`: no key). Another command that had the same key loses it, so
    /// one key never runs two commands; those are returned, to be told.
    pub fn set(&mut self, id: &'static str, b: Option<Binding>, mac: bool) -> Vec<&'static str> {
        let Some(spec) = commands::command(id) else { return Vec::new() };
        let before = self.binding(spec, mac);
        let mut taken = Vec::new();
        if let Some(b) = b {
            for other in COMMANDS.iter().filter(|c| c.id != spec.id) {
                if self.binding(other, mac) == Some(b) {
                    // No key is its default for a command that had none: nothing changed.
                    if other.shortcut_for(mac).and_then(Binding::from_shortcut).is_none() {
                        self.changed.remove(other.id);
                    } else {
                        self.changed.insert(other.id, None);
                    }
                    taken.push(other.id);
                }
            }
        }
        if b == spec.shortcut_for(mac).and_then(Binding::from_shortcut) {
            self.changed.remove(spec.id);
        } else {
            self.changed.insert(spec.id, b);
        }
        // Typage: a key let go goes back to the command it is the default of, if that command was
        // left without a key: Ctrl+Z given to another command for a moment, then changed again,
        // is Undo's again rather than nobody's.
        if let Some(freed) = before.filter(|old| Some(*old) != b) {
            for other in COMMANDS.iter().filter(|c| c.id != spec.id) {
                let is_its_default = other.shortcut_for(mac).and_then(Binding::from_shortcut) == Some(freed);
                if is_its_default && self.changed.get(other.id) == Some(&None) {
                    self.changed.remove(other.id);
                }
            }
        }
        taken
    }

    /// Put `id`'s default key back. A command that had taken that key meanwhile loses it.
    pub fn reset(&mut self, id: &'static str, mac: bool) {
        if let Some(spec) = commands::command(id) {
            let default = spec.shortcut_for(mac).and_then(Binding::from_shortcut);
            self.set(spec.id, default, mac);
        }
    }

    /// Every default key back.
    pub fn reset_all(&mut self) {
        self.changed.clear();
    }

    /// The changes, for the settings: `{ "command id": "cmd+T" or null }`.
    pub fn to_json(&self) -> serde_json::Value {
        let map = self.changed.iter().map(|(id, b)| ((*id).to_owned(), b.map_or(serde_json::Value::Null, |b| b.to_text().into()))).collect();
        serde_json::Value::Object(map)
    }

    /// The changes kept by [`Keymap::to_json`]. Unknown commands and unreadable keys are left out,
    /// and of two commands given the same key only the first keeps it.
    pub fn from_json(v: &serde_json::Value, mac: bool) -> Self {
        let mut keymap = Self::default();
        let Some(map) = v.as_object() else { return keymap };
        for (id, b) in map.iter().take(COMMANDS.len()) {
            let Some(spec) = commands::command(id) else { continue };
            let b = match b {
                serde_json::Value::Null => None,
                serde_json::Value::String(s) => match Binding::parse(s).filter(|b| !reserved(*b)) {
                    Some(b) => Some(b),
                    None => continue,
                },
                _ => continue,
            };
            if b.is_some() && COMMANDS.iter().any(|c| c.id != spec.id && keymap.changed.get(c.id).is_some_and(|o| *o == b)) {
                continue;
            }
            keymap.set(spec.id, b, mac);
        }
        keymap
    }
}

fn id() -> egui::Id {
    egui::Id::unique("pdf_best_keymap")
}

/// Make `keymap` the one labels are written from this frame (menus, tooltips, the palette).
pub fn install(ctx: &egui::Context, keymap: &Arc<Keymap>) {
    ctx.data_mut(|d| d.insert_temp(id(), keymap.clone()));
}

/// The keymap in use (the defaults until the app installs its own).
pub fn current(ctx: &egui::Context) -> Arc<Keymap> {
    ctx.data(|d| d.get_temp::<Arc<Keymap>>(id())).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(key: Key) -> Binding {
        Binding { command: true, shift: false, alt: false, mac_ctrl: false, key }
    }

    #[test]
    fn a_binding_is_kept_as_text_and_read_back() {
        for b in [cmd(Key::T), Binding { shift: true, alt: true, ..cmd(Key::F5) }, cmd(Key::Plus), Binding { command: false, ..cmd(Key::F2) }] {
            assert_eq!(Binding::parse(&b.to_text()), Some(b), "{}", b.to_text());
        }
        for nonsense in ["", "cmd+", "cmd+cmd+T", "super+T", "cmd+Nope", &"cmd+".repeat(20)] {
            assert_eq!(Binding::parse(nonsense), None, "{nonsense}");
        }
    }

    #[test]
    fn a_chosen_key_runs_one_command_only() {
        let mut k = Keymap::default();
        let save = commands::command("file.save").unwrap();
        let ctrl_s = k.binding(save, false).expect("Save has a default key");
        // Giving Ctrl+S to the Typst tool takes it from Save, and says so.
        let taken = k.set("comment.typst", Some(ctrl_s), false);
        assert_eq!(taken, vec!["file.save"]);
        assert_eq!(k.binding_of("comment.typst", false), Some(ctrl_s));
        assert_eq!(k.binding(save, false), None);
        let holders = COMMANDS.iter().filter(|c| k.binding(c, false) == Some(ctrl_s)).count();
        assert_eq!(holders, 1);
        // Resetting Save gives Ctrl+S back to it, and the Typst tool loses it.
        k.reset("file.save", false);
        assert_eq!(k.binding(save, false), Some(ctrl_s));
        assert_eq!(k.binding_of("comment.typst", false), None);
        k.reset_all();
        assert_eq!(k, Keymap::default());
    }

    #[test]
    fn the_choices_survive_a_restart_and_bad_settings_are_left_out() {
        let mut k = Keymap::default();
        k.set("comment.typst", Some(Binding { shift: true, ..cmd(Key::T) }), false);
        k.set("file.save", None, false);
        let again = Keymap::from_json(&k.to_json(), false);
        assert_eq!(again, k);
        let hostile = serde_json::json!({
            "no.such.command": "cmd+T",
            "comment.typst": "cmd+Nope",
            "file.open": 42,
            "file.print": "Escape",
            "comment.typst_edit": "cmd+shift+E",
            "comment.typst_svg": "cmd+shift+E",
        });
        let k = Keymap::from_json(&hostile, false);
        assert_eq!(k.binding_of("comment.typst_edit", false), Binding::parse("cmd+shift+E"));
        assert_ne!(k.binding_of("comment.typst_svg", false), Binding::parse("cmd+shift+E"), "one key, one command");
        assert_eq!(k.binding_of("file.print", false), Keymap::default().binding_of("file.print", false), "Escape is not taken");
        assert_eq!(k.binding_of("file.open", false), Keymap::default().binding_of("file.open", false));
        assert_eq!(Keymap::from_json(&serde_json::json!("nonsense"), false), Keymap::default());
    }

    /// Typage: Ctrl+Z given to another command, which then gets another key, is Undo's again; a
    /// key the person took away on purpose stays away when nothing else had it.
    #[test]
    fn a_key_let_go_goes_back_to_its_command() {
        let mut k = Keymap::default();
        let ctrl_z = Binding::parse("cmd+Z").expect("a key");
        let ctrl_t = Binding::parse("cmd+T").expect("a key");
        assert_eq!(k.set("comment.typst", Some(ctrl_z), false), vec!["edit.undo"]);
        assert_eq!(k.binding_of("edit.undo", false), None);
        k.set("comment.typst", Some(ctrl_t), false);
        assert_eq!(k.binding_of("edit.undo", false), Some(ctrl_z), "Undo has its key back");
        assert!(!k.is_changed("edit.undo"));
        k.set("edit.undo", None, false);
        k.set("comment.typst", None, false);
        assert_eq!(k.binding_of("edit.undo", false), None, "removed on purpose, it stays removed");
    }

    /// A key taken from a command and then given back leaves no change behind: "Default" is offered
    /// only where something differs from the default, and it puts it back.
    #[test]
    fn giving_a_key_back_leaves_nothing_changed() {
        let mut k = Keymap::default();
        let ctrl_j = Binding::parse("cmd+J").expect("a key");
        assert_eq!(k.set("view.hand_tool", Some(ctrl_j), false), vec!["tools.js_console"]);
        k.reset("tools.js_console", false);
        assert!(!k.is_changed("tools.js_console"));
        assert!(!k.is_changed("view.hand_tool"), "Hand had no key and has none again");
        k.set("view.hand_tool", Some(ctrl_j), false);
        k.reset("view.hand_tool", false);
        assert!(!k.is_changed("view.hand_tool"));
        assert_eq!(k.binding_of("view.hand_tool", false), None);
    }
}
