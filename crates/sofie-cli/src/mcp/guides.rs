//! The framework's own guides, embedded so an agent reads them without a
//! checkout of the framework.

use std::fmt::Write as _;

use serde_json::{Value, json};

use super::ToolOutput;

const URI_PREFIX: &str = "sofie://guide/";
const MIME_TYPE: &str = "text/markdown";

struct Guide {
    name: &'static str,
    path: &'static str,
    text: &'static str,
}

// Outside the crate, so `cargo package` would miss them; sofie-cli is built from the workspace.
const GUIDES: [Guide; 2] = [
    Guide {
        name: "structure",
        path: "docs/structure.md",
        text: include_str!("../../../../docs/structure.md"),
    },
    Guide {
        name: "core",
        path: "docs/core.md",
        text: include_str!("../../../../docs/core.md"),
    },
];

struct Section {
    uri: String,
    heading: &'static str,
    guide: &'static Guide,
    text: &'static str,
}

/// A `#`, `##` or `###` heading starts a section; `####` stays inside its parent.
fn sections() -> Vec<Section> {
    GUIDES.iter().flat_map(guide_sections).collect()
}

fn guide_sections(guide: &'static Guide) -> Vec<Section> {
    let mut starts: Vec<(usize, &'static str)> = Vec::new();
    let mut in_code = false;
    let mut offset = 0;
    for line in guide.text.split_inclusive('\n') {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
        } else if let Some(heading) = heading(line).filter(|_| !in_code) {
            starts.push((offset, heading));
        }
        offset += line.len();
    }
    let ends = starts
        .iter()
        .skip(1)
        .map(|(start, _)| *start)
        .chain([guide.text.len()]);
    starts
        .iter()
        .zip(ends)
        .map(|(&(start, heading), end)| Section {
            uri: format!("{URI_PREFIX}{}/{}", guide.name, slug(heading)),
            heading,
            guide,
            text: guide.text[start..end].trim_end(),
        })
        .collect()
}

fn heading(line: &str) -> Option<&str> {
    let hashes = line.bytes().take_while(|byte| *byte == b'#').count();
    if !(1..=3).contains(&hashes) {
        return None;
    }
    line[hashes..].strip_prefix(' ').map(str::trim)
}

fn slug(heading: &str) -> String {
    let lowered = heading.to_lowercase();
    let words: Vec<&str> = lowered
        .split(|letter: char| !letter.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    words.join("-")
}

pub(super) fn resource_list() -> Value {
    let resources: Vec<Value> = sections()
        .iter()
        .map(|section| {
            json!({
                "uri": section.uri,
                "name": section.heading,
                "description": format!("A section of the sofie framework's {}", section.guide.path),
                "mimeType": MIME_TYPE,
            })
        })
        .collect();
    json!({ "resources": resources })
}

pub(super) fn read_resource(uri: &str) -> Option<Value> {
    let section = sections().into_iter().find(|section| section.uri == uri)?;
    Some(json!({
        "contents": [{ "uri": section.uri, "mimeType": MIME_TYPE, "text": section.text }],
    }))
}

/// Sections whose heading holds every word come first, then those whose text does.
pub(super) fn search(words: &str) -> ToolOutput {
    let words: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return ToolOutput::failed("`words` names at least one word to look for".to_owned());
    }
    let holds_all = |text: &str| {
        let text = text.to_lowercase();
        words.iter().all(|word| text.contains(word.as_str()))
    };
    let sections = sections();
    let (in_heading, rest): (Vec<&Section>, Vec<&Section>) = sections
        .iter()
        .partition(|section| holds_all(section.heading));
    let in_text: Vec<&Section> = rest
        .into_iter()
        .filter(|section| holds_all(section.text))
        .collect();
    if in_heading.is_empty() && in_text.is_empty() {
        return ToolOutput::failed(format!(
            "no guide section holds `{}`; `resources/list` lists every section",
            words.join(" ")
        ));
    }
    let mut text = String::from("Read a section with `resources/read` on its URI.\n");
    for (title, found) in [("in headings", in_heading), ("in text", in_text)] {
        if found.is_empty() {
            continue;
        }
        let _ = writeln!(text, "\n{title}:");
        for section in found {
            let _ = writeln!(text, "{}  {}", section.uri, section.heading);
        }
    }
    ToolOutput::done(text)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{sections, slug};

    #[test]
    fn every_section_has_its_own_uri_and_starts_with_its_heading() {
        let sections = sections();

        let uris: HashSet<&str> = sections
            .iter()
            .map(|section| section.uri.as_str())
            .collect();
        assert_eq!(uris.len(), sections.len(), "two headings share a slug");
        for section in &sections {
            assert!(section.text.starts_with('#'), "{}", section.uri);
            assert!(section.text.contains(section.heading), "{}", section.uri);
        }
    }

    #[test]
    fn a_heading_s_slug_keeps_its_words() {
        assert_eq!(slug("`hyper`, directly"), "hyper-directly");
        assert_eq!(
            slug("Unit of work: return what changed"),
            "unit-of-work-return-what-changed"
        );
    }
}
