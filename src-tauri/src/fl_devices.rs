//! FL Studio's MIDI device settings (macOS: ~/Library/Preferences/Image-Line/reg.xml).
//!
//! FL picks the "R9 Chords Link" script for the "R9 Chords" port by itself only
//! when the port is new when FL starts. If FL first sees the port while it is
//! already running (R9-CLOUD opened after FL), it saves the device as disabled
//! with no script, and keeps it that way. So, while FL is closed, R9-CLOUD makes
//! sure the device is enabled with its script and a shared port number (the
//! number pairs FL's input with its output, which the script replies through).
//! FL rewrites reg.xml when it quits, so this never runs while FL is open.

use std::path::{Path, PathBuf};

pub const DEVICE: &str = "R9 Chords";
pub const SCRIPT_FOLDER: &str = "R9 Chords Link";

struct Line {
    text: String,
    /// Key path at this line (the key this line opens or a value belongs to).
    path: Vec<String>,
}

fn key_name(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix("<Key Name=\"")?;
    let end = rest.find('"')?;
    rest[end..].starts_with("\">").then(|| &rest[..end])
}

fn value_of<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let rest = line.trim_start().strip_prefix(&format!("<Value Name=\"{name}\" Type=\""))?;
    let rest = &rest[rest.find('"')? + 1..];
    if rest.starts_with("/>") {
        return Some("");
    }
    let rest = rest.strip_prefix('>')?;
    Some(&rest[..rest.find("</Value>")?])
}

fn parse(xml: &str) -> Vec<Line> {
    let mut path: Vec<String> = Vec::new();
    let mut lines = Vec::new();
    for text in xml.split('\n') {
        if let Some(name) = key_name(text) {
            path.push(name.to_string());
            lines.push(Line { text: text.to_string(), path: path.clone() });
        } else if text.trim_start().starts_with("</Key>") {
            lines.push(Line { text: text.to_string(), path: path.clone() });
            path.pop();
        } else {
            lines.push(Line { text: text.to_string(), path: path.clone() });
        }
    }
    lines
}

fn is_devices(path: &[String], section: &str) -> bool {
    let n = path.len();
    n >= 3
        && path[n - 1] == section
        && path[n - 2] == "Devices"
        && path.iter().any(|p| p == "Image-Line")
        && path[n - 3].starts_with("FL Studio")
}

fn indent(line: &str) -> &str {
    &line[..line.len() - line.trim_start().len()]
}

/// Values wanted in a section's "R9 Chords" key, in FL's order.
pub(crate) fn wanted(section: &str, port: i64) -> Vec<(&'static str, String)> {
    if section == "MIDI input" {
        vec![
            ("Type", "-3".into()),
            ("ScriptFolder", SCRIPT_FOLDER.into()),
            ("IDString", "-".into()),
            ("ConnectionCounter", "0".into()),
            ("Port", port.to_string()),
            ("Enabled", "1".into()),
        ]
    } else {
        vec![("Port", port.to_string()), ("Sync", "0".into()), ("SendAllNotesOff", "1".into()), ("IDString", "-".into())]
    }
}

/// Values that must match (the rest are only filled in when missing).
pub(crate) fn must_match(section: &str, name: &str) -> bool {
    match section {
        "MIDI input" => matches!(name, "Type" | "ScriptFolder" | "Port" | "Enabled"),
        _ => name == "Port",
    }
}

fn value_line(pad: &str, name: &str, value: &str) -> String {
    if value.is_empty() {
        format!("{pad}<Value Name=\"{name}\" Type=\"2\"/>")
    } else {
        format!("{pad}<Value Name=\"{name}\" Type=\"2\">{value}</Value>")
    }
}

/// The port number to use: the device's own if it has one, else a free one.
fn choose_port(lines: &[Line]) -> i64 {
    let mut used = Vec::new();
    let mut own = None;
    for line in lines {
        let Some(port) = value_of(&line.text, "Port").and_then(|v| v.parse::<i64>().ok()) else { continue };
        let n = line.path.len();
        if n < 2 {
            continue;
        }
        let device = &line.path[n - 1];
        if is_devices(&line.path[..n - 1], "MIDI input") || is_devices(&line.path[..n - 1], "MIDI output") {
            if device == DEVICE && port >= 0 {
                own = own.or(Some(port));
            } else if port >= 0 {
                used.push(port);
            }
        }
    }
    own.unwrap_or_else(|| (200..=254).rev().find(|p| !used.contains(p)).unwrap_or(236))
}

/// reg.xml with the R9 Chords device enabled on its script, or None when it
/// already is (or the file has no FL device sections).
pub fn enable_device(xml: &str) -> Option<String> {
    let lines = parse(xml);
    let port = choose_port(&lines);
    let mut out: Vec<String> = Vec::with_capacity(lines.len() + 16);
    let mut changed = false;
    let mut i = 0;
    while i < lines.len() {
        let line = &lines[i];
        let section = ["MIDI input", "MIDI output"].into_iter().find(|s| key_name(&line.text) == Some(s) && is_devices(&line.path, s));
        let Some(section) = section else {
            out.push(line.text.clone());
            i += 1;
            continue;
        };
        // Copy the section, fixing or adding the device key.
        let depth = line.path.len();
        let child_pad = format!("{}  ", indent(&line.text));
        out.push(line.text.clone());
        i += 1;
        let mut found = false;
        while i < lines.len() && !(lines[i].path.len() == depth && lines[i].text.trim_start().starts_with("</Key>")) {
            let l = &lines[i];
            if key_name(&l.text) == Some(DEVICE) && l.path.len() == depth + 1 {
                found = true;
                out.push(l.text.clone());
                i += 1;
                let value_pad = format!("{child_pad}  ");
                let mut seen = Vec::new();
                while i < lines.len() && !(lines[i].path.len() == depth + 1 && lines[i].text.trim_start().starts_with("</Key>")) {
                    let v = &lines[i].text;
                    let mut text = v.clone();
                    for (name, want) in wanted(section, port) {
                        if let Some(current) = value_of(v, name) {
                            seen.push(name);
                            if must_match(section, name) && current != want {
                                text = value_line(indent(v), name, &want);
                                changed = true;
                            }
                        }
                    }
                    out.push(text);
                    i += 1;
                }
                for (name, want) in wanted(section, port) {
                    if !seen.contains(&name) {
                        out.push(value_line(&value_pad, name, &want));
                        changed = true;
                    }
                }
                continue; // the device's </Key> is copied by the loop
            }
            out.push(l.text.clone());
            i += 1;
        }
        if !found {
            out.push(format!("{child_pad}<Key Name=\"{DEVICE}\">"));
            for (name, want) in wanted(section, port) {
                out.push(value_line(&format!("{child_pad}  "), name, &want));
            }
            out.push(format!("{child_pad}</Key>"));
            changed = true;
        }
    }
    changed.then(|| out.join("\n"))
}

pub fn reg_path() -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    Some(std::env::var_os("HOME").map(PathBuf::from)?.join("Library/Preferences/Image-Line/reg.xml"))
}

fn fl_running() -> bool {
    std::process::Command::new("/usr/bin/pgrep")
        .args(["-x", "OsxFL"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(true) // unsure: leave reg.xml alone
}

/// Fix reg.xml when FL is closed. Returns true when it was changed.
pub fn ensure_enabled(path: &Path) -> anyhow::Result<bool> {
    if fl_running() {
        return Ok(false);
    }
    let Ok(xml) = std::fs::read_to_string(path) else { return Ok(false) };
    let Some(fixed) = enable_device(&xml) else { return Ok(false) };
    let backup = path.with_extension("xml.r9-backup");
    if !backup.exists() {
        std::fs::write(&backup, &xml)?;
    }
    let temp = path.with_extension("xml.r9-tmp");
    std::fs::write(&temp, fixed)?;
    std::fs::rename(temp, path)?;
    Ok(true)
}

fn modified(path: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Keep the device enabled: check now and whenever FL is closed. reg.xml is
/// read again only after it changes (FL writes it), and FL is looked for only then.
pub fn watch() {
    let Some(path) = reg_path() else { return };
    std::thread::spawn(move || {
        let mut checked = None;
        loop {
            let now = modified(&path);
            if now.is_some() && now != checked {
                if fl_running() {
                    // Check again once FL is closed.
                } else {
                    match ensure_enabled(&path) {
                        Ok(true) => tracing::info!("Enabled R9 Chords Link in FL Studio's MIDI settings"),
                        Ok(false) => {}
                        Err(error) => tracing::warn!(%error, "Could not update FL Studio's MIDI settings"),
                    }
                    // Our own write counts as seen.
                    checked = modified(&path);
                }
            }
            std::thread::sleep(std::time::Duration::from_secs(15));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const DISABLED: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<Key1>
  <Key Name="HKEY_CURRENT_USER">
    <Key Name="Software">
      <Key Name="Image-Line">
        <Key Name="FL Studio 26">
          <Key Name="Devices">
            <Key Name="MIDI input">
              <Key Name="from Max 1">
                <Value Name="Type" Type="2">0</Value>
                <Value Name="Port" Type="2">236</Value>
                <Value Name="Enabled" Type="2">0</Value>
              </Key>
              <Key Name="R9 Chords">
                <Value Name="Type" Type="2">0</Value>
                <Value Name="ScriptFolder" Type="2"/>
                <Value Name="IDString" Type="2">-</Value>
                <Value Name="ConnectionCounter" Type="2">0</Value>
                <Value Name="Port" Type="2">-1</Value>
                <Value Name="Enabled" Type="2">0</Value>
              </Key>
            </Key>
            <Key Name="MIDI output">
              <Key Name="R9 Chords">
                <Value Name="Port" Type="2">-1</Value>
                <Value Name="Sync" Type="2">0</Value>
              </Key>
            </Key>
          </Key>
        </Key>
      </Key>
    </Key>
  </Key>
</Key1>"#;

    fn device_values(xml: &str, section: &str) -> Vec<(String, String)> {
        let lines = parse(xml);
        lines
            .iter()
            .filter(|l| {
                let n = l.path.len();
                n >= 2 && l.path[n - 1] == DEVICE && is_devices(&l.path[..n - 1], section)
            })
            .filter_map(|l| {
                let t = l.text.trim_start().strip_prefix("<Value Name=\"")?;
                let name = &t[..t.find('"')?];
                Some((name.to_string(), value_of(&l.text, name)?.to_string()))
            })
            .collect()
    }

    #[test]
    fn a_disabled_device_is_enabled_on_its_script_with_a_free_shared_port() {
        let fixed = enable_device(DISABLED).expect("changed");
        let input = device_values(&fixed, "MIDI input");
        assert!(input.contains(&("Type".into(), "-3".into())), "{input:?}");
        assert!(input.contains(&("ScriptFolder".into(), SCRIPT_FOLDER.into())));
        assert!(input.contains(&("Enabled".into(), "1".into())));
        let port = input.iter().find(|(n, _)| n == "Port").unwrap().1.clone();
        assert_ne!(port, "236"); // taken by another device
        assert_ne!(port, "-1");
        let output = device_values(&fixed, "MIDI output");
        assert!(output.contains(&("Port".into(), port)), "{output:?}");
        assert!(output.contains(&("SendAllNotesOff".into(), "1".into())));
        // Other devices and the rest of the file are untouched.
        assert!(fixed.contains("<Key Name=\"from Max 1\">\n                <Value Name=\"Type\" Type=\"2\">0</Value>"));
        assert_eq!(enable_device(&fixed), None, "a second pass changes nothing");
    }

    #[test]
    fn a_missing_device_is_added_to_both_sections() {
        let without = DISABLED
            .split('\n')
            .scan(false, |skip, line| {
                let starts = line.trim_start() == "<Key Name=\"R9 Chords\">";
                if starts {
                    *skip = true;
                }
                let keep = !*skip;
                if *skip && line.trim_start() == "</Key>" {
                    *skip = false;
                }
                Some(if keep { Some(line) } else { None })
            })
            .flatten()
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!without.contains("R9 Chords"));
        let fixed = enable_device(&without).expect("changed");
        assert_eq!(device_values(&fixed, "MIDI input").len(), 6);
        assert_eq!(device_values(&fixed, "MIDI output").len(), 4);
        assert!(fixed.contains("              <Key Name=\"R9 Chords\">\n                <Value Name=\"Type\" Type=\"2\">-3</Value>"));
    }

    #[test]
    fn a_working_device_keeps_its_port() {
        let working = DISABLED
            .replace("<Value Name=\"Type\" Type=\"2\">0</Value>\n                <Value Name=\"ScriptFolder\" Type=\"2\"/>", "<Value Name=\"Type\" Type=\"2\">-3</Value>\n                <Value Name=\"ScriptFolder\" Type=\"2\">R9 Chords Link</Value>")
            .replace("<Value Name=\"Port\" Type=\"2\">-1</Value>\n                <Value Name=\"Enabled\" Type=\"2\">0</Value>", "<Value Name=\"Port\" Type=\"2\">240</Value>\n                <Value Name=\"Enabled\" Type=\"2\">1</Value>")
            .replace("<Value Name=\"Port\" Type=\"2\">-1</Value>\n                <Value Name=\"Sync\"", "<Value Name=\"Port\" Type=\"2\">240</Value>\n                <Value Name=\"Sync\"");
        let fixed = enable_device(&working).expect("output values were missing");
        assert!(device_values(&fixed, "MIDI input").contains(&("Port".into(), "240".into())));
        assert!(device_values(&fixed, "MIDI output").contains(&("Port".into(), "240".into())));
    }

    #[test]
    fn files_without_fl_devices_are_left_alone() {
        assert_eq!(enable_device("<Key1>\n</Key1>"), None);
    }
}
