use super::{load, store};
use gsp_core::{
    AgentKind, ColorMode,
    NewButton::{Agent, Terminal, Unset},
    Settings, Theme,
};
use std::{fs, io, path::Path};

fn load_bytes(bytes: &[u8]) -> io::Result<Settings> {
    let home = tempfile::tempdir()?;
    let path = home.path().join("settings");
    fs::write(&path, bytes)?;
    let loaded = load(home.path());
    assert_eq!(fs::read(path)?, bytes);
    loaded
}

#[test]
fn every_saved_format_still_loads() -> io::Result<()> {
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/preservation");
    let agent = Agent(gsp_agents::DEFAULT.kind());
    for (sample, new_buttons, notification_sounds, copy_on_select) in [
        ("settings", [agent, Unset], true, true),
        ("settings-2", [agent, Unset], false, true),
        ("settings-3", [agent, Unset], true, false),
        ("settings-3-terminal", [Terminal, Unset], false, true),
        ("settings-3-unset", [Unset, Unset], false, false),
        ("settings-4", [agent, Terminal], true, false),
        ("settings-5", [agent, Terminal], true, false),
    ] {
        let expected = Settings {
            font: "Synthetic".into(),
            font_size: 17,
            new_buttons,
            notification_sounds,
            copy_on_select,
            ..Settings::default()
        };
        let bytes = fs::read(samples.join("current").join(sample))?;
        assert_eq!(load_bytes(&bytes)?, expected, "{sample}");
    }
    let expected = Settings {
        shell: Some("C:/Windows/System32/cmd.exe".into()),
        font: "Cascadia Mono".into(),
        font_size: 19,
        color_mode: ColorMode::Dark,
        dark_theme: Theme::Nord,
        light_theme: Theme::GithubLight,
        new_buttons: [agent, Unset],
        notifications: false,
        ..Settings::default()
    };
    let bytes = fs::read(samples.join("v0.3.0/settings"))?;
    assert_eq!(load_bytes(&bytes)?, expected);
    Ok(())
}

#[test]
fn a_setting_missing_from_the_file_takes_its_default() -> io::Result<()> {
    let loaded = load_bytes(br#"GSP-settings-5:{"font_size":19}"#)?;
    let expected = Settings {
        font_size: 19,
        ..Settings::default()
    };
    assert_eq!(loaded, expected);
    Ok(())
}

#[test]
fn a_file_not_understood_in_full_is_refused_unchanged() {
    for fields in [
        r#"{"from_a_later_version":true}"#,
        r#"{"dark_theme":"Unknown"}"#,
        r#"{"notifications":1}"#,
        r#"{"font_size":3}"#,
        r#"{"editor_font":" "}"#,
        r#"{"editor_font_size":33}"#,
        r#"{"auto_save":"Unknown"}"#,
        r#"{"font_size":19"#,
        "{}{}",
        "[]",
    ] {
        assert!(
            load_bytes(format!("GSP-settings-5:{fields}").as_bytes()).is_err(),
            "{fields}"
        );
    }
    for bytes in [
        &b"GSP-settings-6:{}"[..],
        b"GSP-settings-4:",
        b"",
        b"future format",
    ] {
        assert!(load_bytes(bytes).is_err(), "{bytes:?}");
    }
}

#[test]
fn saved_choices_load_again() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    for mode in [ColorMode::System, ColorMode::Dark, ColorMode::Light] {
        let saved = Settings {
            color_mode: mode,
            new_buttons: [Terminal, Agent(AgentKind(2))],
            notifications: false,
            ..Settings::default()
        };
        store(home.path(), &Settings::default(), &saved)?;
        assert_eq!(load(home.path())?, saved);
    }
    Ok(())
}

#[test]
fn a_missing_shell_blocks_only_choosing_it() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let saved = Settings {
        shell: Some(home.path().join("uninstalled.exe")),
        ..Settings::default()
    };
    fs::write(
        home.path().join("settings"),
        [b"GSP-settings-5:", &serde_json::to_vec(&saved)?[..]].concat(),
    )?;
    assert_eq!(load(home.path())?, saved);

    let larger = Settings {
        font_size: 19,
        ..saved.clone()
    };
    store(home.path(), &saved, &larger)?;
    assert_eq!(load(home.path())?, larger);

    let other = Settings {
        shell: Some(home.path().join("other.exe")),
        ..larger.clone()
    };
    assert!(store(home.path(), &larger, &other).is_err());
    let default = Settings {
        shell: None,
        ..larger.clone()
    };
    store(home.path(), &larger, &default)?;
    assert!(store(home.path(), &default, &larger).is_err());
    assert_eq!(load(home.path())?, default);
    Ok(())
}

// Names, not positions, are what saved files depend on.
#[test]
fn saved_names_are_stable() -> io::Result<()> {
    let modes = [ColorMode::System, ColorMode::Dark, ColorMode::Light];
    assert_eq!(
        serde_json::to_string(&modes)?,
        r#"["System","Dark","Light"]"#
    );
    assert_eq!(
        serde_json::to_string(&[Unset, Terminal, Agent(AgentKind(2))])?,
        r#"["Unset","Terminal",{"Agent":2}]"#
    );
    let names = serde_json::to_string(&Theme::ALL)?;
    assert_eq!(
        names,
        r#"["Dark","Light","CodeDark","CodeLight","OneDark","Dracula","TokyoNight","Catppuccin","Gruvbox","Nord","GithubDark","GithubLight"]"#
    );
    Ok(())
}
