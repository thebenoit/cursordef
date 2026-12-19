//! Pure formatting of accelerator strings ("Control+Alt+D") into user-facing labels
//! ("⌃⌥D" on macOS, "Ctrl+Alt+D" on Windows).

/// How a shortcut label is rendered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutLabelStyle {
    /// macOS menu symbols, no separator: ⌃⌥⇧⌘D.
    MacSymbols,
    /// Windows text names joined by "+": Ctrl+Alt+Shift+Win+D.
    WindowsText,
}

/// Modifier keys, declared in display order (Apple HIG order ⌃⌥⇧⌘, mirrored on Windows).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ModifierKey {
    Control,
    Alt,
    Shift,
    Super,
}

/// One token of an accelerator string after classification.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ShortcutToken {
    Modifier(ModifierKey),
    Key(String),
}

/// Returns the label style of the platform this binary was built for.
pub fn current_platform_label_style() -> ShortcutLabelStyle {
    if cfg!(target_os = "macos") {
        ShortcutLabelStyle::MacSymbols
    } else {
        ShortcutLabelStyle::WindowsText
    }
}

/// Formats an accelerator for display; modifiers are de-duplicated and put in canonical order.
pub fn format_shortcut_label(accelerator: &str, style: ShortcutLabelStyle) -> String {
    let tokens: Vec<ShortcutToken> = split_accelerator(accelerator)
        .map(|token| classify_token(token, style))
        .collect();
    let modifiers = sorted_unique_modifiers(&tokens);
    let keys = tokens.iter().filter_map(|token| match token {
        ShortcutToken::Key(key) => Some(format_key_label(key, style)),
        ShortcutToken::Modifier(_) => None,
    });
    let parts: Vec<String> = modifiers
        .into_iter()
        .map(|modifier| format_modifier_label(modifier, style).to_string())
        .chain(keys)
        .collect();
    join_label_parts(&parts, style)
}

/// Splits on "+" and drops blank tokens (handles spaces and stray separators).
fn split_accelerator(accelerator: &str) -> impl Iterator<Item = &str> {
    accelerator.split('+').map(str::trim).filter(|token| !token.is_empty())
}

/// Classifies a token as a modifier (case-insensitive aliases) or a main key.
fn classify_token(token: &str, style: ShortcutLabelStyle) -> ShortcutToken {
    match token.to_ascii_lowercase().as_str() {
        "control" | "ctrl" => ShortcutToken::Modifier(ModifierKey::Control),
        "alt" | "option" | "opt" => ShortcutToken::Modifier(ModifierKey::Alt),
        "shift" => ShortcutToken::Modifier(ModifierKey::Shift),
        "super" | "cmd" | "command" | "meta" | "win" | "windows" => {
            ShortcutToken::Modifier(ModifierKey::Super)
        }
        // Tauri's cross-platform alias: Command on macOS, Control elsewhere.
        "commandorcontrol" | "cmdorctrl" | "cmdorcontrol" | "commandorctrl" => {
            ShortcutToken::Modifier(resolve_command_or_control(style))
        }
        _ => ShortcutToken::Key(token.to_string()),
    }
}

/// Resolves the "CommandOrControl" alias for the given platform style.
fn resolve_command_or_control(style: ShortcutLabelStyle) -> ModifierKey {
    match style {
        ShortcutLabelStyle::MacSymbols => ModifierKey::Super,
        ShortcutLabelStyle::WindowsText => ModifierKey::Control,
    }
}

/// Collects the modifiers in canonical display order without duplicates.
fn sorted_unique_modifiers(tokens: &[ShortcutToken]) -> Vec<ModifierKey> {
    let mut modifiers: Vec<ModifierKey> = tokens
        .iter()
        .filter_map(|token| match token {
            ShortcutToken::Modifier(modifier) => Some(*modifier),
            ShortcutToken::Key(_) => None,
        })
        .collect();
    modifiers.sort();
    modifiers.dedup();
    modifiers
}

/// Display text of one modifier.
fn format_modifier_label(modifier: ModifierKey, style: ShortcutLabelStyle) -> &'static str {
    match (style, modifier) {
        (ShortcutLabelStyle::MacSymbols, ModifierKey::Control) => "⌃",
        (ShortcutLabelStyle::MacSymbols, ModifierKey::Alt) => "⌥",
        (ShortcutLabelStyle::MacSymbols, ModifierKey::Shift) => "⇧",
        (ShortcutLabelStyle::MacSymbols, ModifierKey::Super) => "⌘",
        (ShortcutLabelStyle::WindowsText, ModifierKey::Control) => "Ctrl",
        (ShortcutLabelStyle::WindowsText, ModifierKey::Alt) => "Alt",
        (ShortcutLabelStyle::WindowsText, ModifierKey::Shift) => "Shift",
        (ShortcutLabelStyle::WindowsText, ModifierKey::Super) => "Win",
    }
}

/// Display text of a main key: strips "Key"/"Digit" prefixes, names special keys.
fn format_key_label(key: &str, style: ShortcutLabelStyle) -> String {
    if let Some(special) = special_key_label(key, style) {
        return special.to_string();
    }
    let without_prefix = strip_key_code_prefix(key);
    // Single letters are shown upper-case ("d" -> "D"); longer names ("F5") are kept as typed.
    if without_prefix.chars().count() == 1 {
        without_prefix.to_uppercase()
    } else {
        without_prefix.to_string()
    }
}

/// Removes the W3C key-code prefixes used by Tauri ("KeyD" -> "D", "Digit1" -> "1").
fn strip_key_code_prefix(key: &str) -> &str {
    for prefix in ["Key", "Digit"] {
        if let Some(rest) = key.strip_prefix(prefix)
            && rest.chars().count() == 1
        {
            return rest;
        }
    }
    key
}

/// Names for non-character keys, or `None` for ordinary keys.
fn special_key_label(key: &str, style: ShortcutLabelStyle) -> Option<&'static str> {
    let is_mac = style == ShortcutLabelStyle::MacSymbols;
    let label = match key.to_ascii_lowercase().as_str() {
        "escape" | "esc" => if is_mac { "⎋" } else { "Esc" },
        "enter" | "return" => if is_mac { "↩" } else { "Enter" },
        "tab" => if is_mac { "⇥" } else { "Tab" },
        "backspace" => if is_mac { "⌫" } else { "Backspace" },
        "delete" => if is_mac { "⌦" } else { "Suppr" },
        "space" => "Espace",
        "arrowup" | "up" => "↑",
        "arrowdown" | "down" => "↓",
        "arrowleft" | "left" => "←",
        "arrowright" | "right" => "→",
        _ => return None,
    };
    Some(label)
}

/// Joins the parts: macOS symbols are concatenated, Windows names use "+".
fn join_label_parts(parts: &[String], style: ShortcutLabelStyle) -> String {
    match style {
        ShortcutLabelStyle::MacSymbols => parts.concat(),
        ShortcutLabelStyle::WindowsText => parts.join("+"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAC: ShortcutLabelStyle = ShortcutLabelStyle::MacSymbols;
    const WIN: ShortcutLabelStyle = ShortcutLabelStyle::WindowsText;

    #[test]
    fn default_shortcut_on_macos_uses_symbols() {
        assert_eq!(format_shortcut_label("Control+Alt+D", MAC), "⌃⌥D");
    }

    #[test]
    fn default_shortcut_on_windows_uses_text() {
        assert_eq!(format_shortcut_label("Control+Alt+D", WIN), "Ctrl+Alt+D");
    }

    #[test]
    fn modifiers_are_put_in_canonical_order() {
        assert_eq!(format_shortcut_label("Super+Shift+Alt+Control+K", MAC), "⌃⌥⇧⌘K");
        assert_eq!(format_shortcut_label("Super+Shift+Alt+Control+K", WIN), "Ctrl+Alt+Shift+Win+K");
    }

    #[test]
    fn modifier_aliases_are_case_insensitive() {
        assert_eq!(format_shortcut_label("ctrl+OPTION+shift+cmd+k", MAC), "⌃⌥⇧⌘K");
        assert_eq!(format_shortcut_label("CONTROL+alt+META+k", WIN), "Ctrl+Alt+Win+K");
    }

    #[test]
    fn command_or_control_resolves_per_platform() {
        assert_eq!(format_shortcut_label("CommandOrControl+Shift+D", MAC), "⇧⌘D");
        assert_eq!(format_shortcut_label("CmdOrCtrl+Shift+D", WIN), "Ctrl+Shift+D");
    }

    #[test]
    fn duplicate_modifiers_are_shown_once() {
        assert_eq!(format_shortcut_label("Control+Ctrl+Alt+D", MAC), "⌃⌥D");
        assert_eq!(format_shortcut_label("CmdOrCtrl+Control+D", WIN), "Ctrl+D");
    }

    #[test]
    fn spaces_and_empty_tokens_are_ignored() {
        assert_eq!(format_shortcut_label("  Control + Alt +  D ", WIN), "Ctrl+Alt+D");
        assert_eq!(format_shortcut_label("Control++Alt+D+", MAC), "⌃⌥D");
    }

    #[test]
    fn key_code_prefixes_are_stripped() {
        assert_eq!(format_shortcut_label("Control+Alt+KeyD", MAC), "⌃⌥D");
        assert_eq!(format_shortcut_label("Control+Digit1", WIN), "Ctrl+1");
    }

    #[test]
    fn lowercase_single_letter_is_uppercased() {
        assert_eq!(format_shortcut_label("control+alt+d", WIN), "Ctrl+Alt+D");
    }

    #[test]
    fn function_and_unknown_keys_are_kept_as_typed() {
        assert_eq!(format_shortcut_label("Alt+F5", WIN), "Alt+F5");
        assert_eq!(format_shortcut_label("Alt+Keyboard", MAC), "⌥Keyboard");
    }

    #[test]
    fn escape_is_named_per_platform() {
        assert_eq!(format_shortcut_label("Escape", MAC), "⎋");
        assert_eq!(format_shortcut_label("Escape", WIN), "Esc");
    }

    #[test]
    fn special_keys_have_readable_names() {
        assert_eq!(format_shortcut_label("Shift+Enter", MAC), "⇧↩");
        assert_eq!(format_shortcut_label("Control+Space", WIN), "Ctrl+Espace");
        assert_eq!(format_shortcut_label("Alt+ArrowUp", WIN), "Alt+↑");
    }

    #[test]
    fn empty_or_blank_accelerator_gives_empty_label() {
        assert_eq!(format_shortcut_label("", MAC), "");
        assert_eq!(format_shortcut_label("  +  ", WIN), "");
    }

    #[test]
    fn modifiers_only_are_still_formatted() {
        assert_eq!(format_shortcut_label("Control+Alt", MAC), "⌃⌥");
        assert_eq!(format_shortcut_label("Control+Alt", WIN), "Ctrl+Alt");
    }

    #[test]
    fn current_platform_style_matches_the_build_target() {
        let expected = if cfg!(target_os = "macos") { MAC } else { WIN };
        assert_eq!(current_platform_label_style(), expected);
    }
}
