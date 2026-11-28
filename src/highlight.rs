use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use syntect::{
    easy::HighlightLines,
    highlighting::ThemeSet,
    parsing::{SyntaxReference, SyntaxSet},
    util::LinesWithEndings,
};
use windows::{
    Win32::Foundation::COLORREF,
    core::{PCWSTR, w},
};

use crate::theme::rgb;

pub const MAX_HIGHLIGHT_BYTES: usize = 512 * 1024;
const MAX_COLOR_RANGES: usize = 24_000;

pub struct Language {
    pub label: PCWSTR,
    extension: Option<&'static str>,
}

pub const LANGUAGES: &[Language] = &[
    Language {
        label: w!("Otomatik"),
        extension: None,
    },
    Language {
        label: w!("Düz metin"),
        extension: None,
    },
    Language {
        label: w!("HTML"),
        extension: Some("html"),
    },
    Language {
        label: w!("CSS"),
        extension: Some("css"),
    },
    Language {
        label: w!("JavaScript"),
        extension: Some("js"),
    },
    Language {
        label: w!("JSON"),
        extension: Some("json"),
    },
    Language {
        label: w!("XML"),
        extension: Some("xml"),
    },
    Language {
        label: w!("Rust"),
        extension: Some("rs"),
    },
    Language {
        label: w!("Python"),
        extension: Some("py"),
    },
    Language {
        label: w!("C"),
        extension: Some("c"),
    },
    Language {
        label: w!("C++"),
        extension: Some("cpp"),
    },
    Language {
        label: w!("C#"),
        extension: Some("cs"),
    },
    Language {
        label: w!("Java"),
        extension: Some("java"),
    },
    Language {
        label: w!("Go"),
        extension: Some("go"),
    },
    Language {
        label: w!("Shell"),
        extension: Some("sh"),
    },
    Language {
        label: w!("SQL"),
        extension: Some("sql"),
    },
];

pub struct Span {
    pub start: i32,
    pub end: i32,
    pub color: COLORREF,
}

pub struct Request {
    pub revision: u64,
    pub path: PathBuf,
    pub text: String,
    pub dark: bool,
    pub language: usize,
}

pub struct Reply {
    pub revision: u64,
    pub spans: Vec<Span>,
    pub syntax: Option<String>,
}

pub struct Highlighter {
    pub requests: Sender<Request>,
    pub replies: Receiver<Reply>,
}

impl Highlighter {
    pub fn start() -> std::io::Result<Self> {
        let (requests, inbox) = mpsc::channel::<Request>();
        let (outbox, replies) = mpsc::channel();
        thread::Builder::new()
            .name("syntax".into())
            .spawn(move || {
                let mut resources = None;
                while let Ok(mut request) = inbox.recv() {
                    while let Ok(newer) = inbox.try_recv() {
                        request = newer;
                    }
                    let (syntaxes, themes) = resources.get_or_insert_with(|| {
                        (
                            SyntaxSet::load_defaults_newlines(),
                            ThemeSet::load_defaults(),
                        )
                    });
                    let revision = request.revision;
                    let syntax = identify(&request, syntaxes);
                    let spans = syntax
                        .and_then(|syntax| parse(&request, syntax, syntaxes, themes))
                        .unwrap_or_default();
                    let syntax = syntax.map(|syntax| syntax.name.clone());
                    if outbox
                        .send(Reply {
                            revision,
                            spans,
                            syntax,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })?;
        Ok(Self { requests, replies })
    }
}

fn identify<'a>(request: &Request, syntaxes: &'a SyntaxSet) -> Option<&'a SyntaxReference> {
    if request.language != 0 {
        return LANGUAGES
            .get(request.language)
            .and_then(|option| option.extension)
            .and_then(|ext| syntaxes.find_syntax_by_extension(ext));
    }
    request
        .path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| syntaxes.find_syntax_by_extension(name))
        .or_else(|| {
            request
                .path
                .extension()
                .and_then(|ext| ext.to_str())
                .and_then(|ext| syntaxes.find_syntax_by_extension(&ext.to_ascii_lowercase()))
        })
        .filter(|syntax| syntax.name != "Plain Text")
        .or_else(|| {
            request
                .text
                .lines()
                .next()
                .and_then(|line| syntaxes.find_syntax_by_first_line(line))
        })
        .or_else(|| {
            detect_content(&request.text).and_then(|ext| syntaxes.find_syntax_by_extension(ext))
        })
}

fn detect_content(text: &str) -> Option<&'static str> {
    // Limit content sniffing to the beginning of the document. Require recognizable syntax so that
    // ordinary .txt documents and prose containing a single keyword retain plain text formatting.
    let sample = &text[..text.floor_char_boundary(text.len().min(32 * 1024))];
    let trimmed = sample.trim_start_matches('\u{feff}').trim_start();
    let lower = trimmed.to_ascii_lowercase();
    let html_tag = [
        "html", "head", "body", "div", "script", "style", "section", "table", "form", "main",
        "span", "title", "meta", "link",
    ]
    .iter()
    .any(|tag| {
        lower.match_indices(&format!("<{tag}")).any(|(at, prefix)| {
            lower
                .as_bytes()
                .get(at + prefix.len())
                .is_some_and(|byte| *byte == b'>' || byte.is_ascii_whitespace())
        })
    });
    if lower.starts_with("<?xml") {
        return Some("xml");
    }
    if lower.contains("<!doctype html") || (trimmed.starts_with('<') && html_tag) {
        return Some("html");
    }
    if trimmed.starts_with(['{', '[']) {
        let first = trimmed[1..].trim_start();
        if first
            .strip_prefix('"')
            .and_then(|part| part.split_once('"'))
            .is_some_and(|(_, rest)| rest.trim_start().starts_with(':'))
            || (trimmed.starts_with('[') && first.starts_with('{') && first.contains("\":"))
        {
            return Some("json");
        }
    }
    let lines = || trimmed.lines().take(120).map(str::trim_start);
    if lines().any(|line| {
        (line.starts_with("fn ") || line.starts_with("pub fn ") || line.starts_with("async fn "))
            && line.contains('(')
    }) || trimmed.contains("println!(")
    {
        return Some("rs");
    }
    if lines().any(|line| {
        (line.starts_with("def ") || line.starts_with("async def "))
            && line.contains('(')
            && line.contains(":")
    }) || lines().any(|line| line.starts_with("from ") && line.contains(" import "))
    {
        return Some("py");
    }
    if lines()
        .any(|line| line.starts_with("#include") && (line.contains('<') || line.contains('"')))
    {
        return Some(
            if trimmed.contains("std::") || trimmed.contains("<iostream>") {
                "cpp"
            } else {
                "c"
            },
        );
    }
    if trimmed.contains("console.log(")
        || lines().any(|line| {
            line.starts_with("function ") && line.contains('(') && trimmed.contains('{')
        })
        || (lines().any(|line| {
            ["const ", "let ", "var "]
                .iter()
                .any(|prefix| line.starts_with(prefix))
                && line.contains('=')
        }) && (trimmed.contains(';') || trimmed.contains("=>")))
    {
        return Some("js");
    }
    if (trimmed.starts_with(['.', '#']) || trimmed.starts_with("@media"))
        && trimmed.contains('{')
        && trimmed.contains(':')
        && trimmed.contains('}')
    {
        return Some("css");
    }
    None
}

fn parse(
    request: &Request,
    syntax: &SyntaxReference,
    syntaxes: &SyntaxSet,
    themes: &ThemeSet,
) -> Option<Vec<Span>> {
    let theme = themes.themes.get(if request.dark {
        "base16-ocean.dark"
    } else {
        "InspiredGitHub"
    })?;
    let mut highlight = HighlightLines::new(syntax, theme);
    let mut spans: Vec<Span> = Vec::new();
    let mut start = 0;
    for line in LinesWithEndings::from(&request.text) {
        if line.len() > 16 * 1024 {
            return None;
        }
        for (style, part) in highlight.highlight_line(line, syntaxes).ok()? {
            let end = start + part.encode_utf16().count() as i32;
            if start != end && Some(style.foreground) != theme.settings.foreground {
                let color = rgb(style.foreground.r, style.foreground.g, style.foreground.b);
                if let Some(previous) = spans
                    .last_mut()
                    .filter(|span| span.end == start && span.color == color)
                {
                    previous.end = end;
                } else {
                    if spans.len() == MAX_COLOR_RANGES {
                        return None;
                    }
                    spans.push(Span { start, end, color });
                }
            }
            start = end;
        }
    }
    Some(spans)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_ranges_follow_utf16_positions_and_the_selected_theme() {
        let syntaxes = SyntaxSet::load_defaults_newlines();
        let themes = ThemeSet::load_defaults();
        let source = "// İstanbul 😀\nfn main() {}\n";
        let spans = |dark| {
            let request = Request {
                revision: 1,
                path: "example.RS".into(),
                text: source.into(),
                dark,
                language: 0,
            };
            parse(
                &request,
                identify(&request, &syntaxes).unwrap(),
                &syntaxes,
                &themes,
            )
            .unwrap()
        };
        let start = "// İstanbul 😀\n".encode_utf16().count() as i32;
        let keyword_color = |spans: Vec<Span>| {
            spans
                .into_iter()
                .find(|span| span.start == start && span.end >= start + 2)
                .unwrap()
                .color
        };
        assert_ne!(keyword_color(spans(true)), keyword_color(spans(false)));
    }

    #[test]
    fn txt_content_is_detected_and_manual_language_takes_priority() {
        let syntaxes = SyntaxSet::load_defaults_newlines();
        let mut request = Request {
            revision: 0,
            path: "notes.txt".into(),
            text: "<!DOCTYPE html>\n<div>Merhaba</div>".into(),
            dark: false,
            language: 0,
        };
        assert_eq!(identify(&request, &syntaxes).unwrap().name, "HTML");
        request.text = "Bugün HTML ile ilgili bir not aldım.".into();
        assert!(identify(&request, &syntaxes).is_none());
        request.language = 2;
        assert_eq!(identify(&request, &syntaxes).unwrap().name, "HTML");
        for language in LANGUAGES.iter().filter_map(|option| option.extension) {
            assert!(
                syntaxes.find_syntax_by_extension(language).is_some(),
                "{language}"
            );
        }
    }
}
