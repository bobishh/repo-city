//! Shared syntax colors with UTF-8 byte ranges for the source views.
use std::ops::Range;

#[cfg(not(target_arch = "wasm32"))]
mod textmate;

#[cfg(not(target_arch = "wasm32"))]
pub use textmate::highlight;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Keyword,
    String,
    Comment,
    Number,
    Type,
    Function,
}
#[derive(Clone, Debug)]
pub struct Span {
    pub bytes: Range<usize>,
    pub kind: Kind,
}
#[derive(Clone, Debug)]
pub struct Line {
    pub number: usize,
    pub text: String,
    pub spans: Vec<Span>,
}

fn lines_with_spans(source: &str, spans: &[Span]) -> Vec<Line> {
    let mut offset = 0;
    let mut first = 0;
    source
        .split_inclusive('\n')
        .enumerate()
        .map(|(i, raw)| {
            let text = raw.trim_end_matches('\n').trim_end_matches('\r');
            let end = offset + text.len();
            while first < spans.len() && spans[first].bytes.end <= offset {
                first += 1;
            }
            let line_spans = spans[first..]
                .iter()
                .take_while(|s| s.bytes.start < end)
                .map(|s| Span {
                    bytes: s.bytes.start.max(offset) - offset..s.bytes.end.min(end) - offset,
                    kind: s.kind,
                })
                .collect();
            offset += raw.len();
            Line {
                number: i + 1,
                text: text.into(),
                spans: line_spans,
            }
        })
        .collect()
}

#[cfg(target_arch = "wasm32")]
pub fn highlight(path: &str, source: &str) -> Vec<Line> {
    let packed = crate::browser_syntax_spans(path, source);
    let spans = packed
        .chunks_exact(3)
        .filter_map(|span| {
            let kind = match span[2] {
                1 => Kind::Keyword,
                2 => Kind::String,
                3 => Kind::Comment,
                4 => Kind::Number,
                5 => Kind::Type,
                6 => Kind::Function,
                _ => return None,
            };
            let bytes = span[0] as usize..span[1] as usize;
            (!bytes.is_empty() && source.get(bytes.clone()).is_some())
                .then_some(Span { bytes, kind })
        })
        .collect::<Vec<_>>();
    lines_with_spans(source, &spans)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_highlights_files_from_the_shared_syntax_catalog() {
        for (path, source) in [
            ("main.c", "int main(void) { return 42; }"),
            ("city.cpp", "class City { public: int size = 1; };"),
            ("City.java", "class City { private int size = 1; }"),
            ("main.kt", "fun main() { val name = \"City\" }"),
            ("city.css", ".city { color: #fed; font-size: 15px; }"),
            ("Rakefile", "task :city do\n  puts 'город'\nend"),
            ("City.swift", "func city() -> String { \"город\" }"),
            ("city.roc", "city = \"город\""),
            ("src/main.py", "def read():\n    return 'город 🦀'"),
            ("index.html", "<section title=\"город\">hello</section>"),
            ("Dockerfile", "FROM alpine:3.21\nRUN echo city"),
            ("launch", "#!/usr/bin/env python3\nprint('город')"),
        ] {
            let lines = highlight(path, source);
            assert!(lines.iter().any(|line| !line.spans.is_empty()), "{path}");
            assert!(
                lines
                    .iter()
                    .map(|line| line.text.as_str())
                    .eq(source.lines())
            );
            for line in lines {
                assert!(
                    line.spans
                        .iter()
                        .all(|span| line.text.get(span.bytes.clone()).is_some())
                );
            }
        }
    }

    #[test]
    fn go_source_highlights_code_tokens() {
        let lines = highlight(
            "cmd/main.go",
            "package main\nimport \"fmt\"\nfunc main() { fmt.Println(\"λ\", 'λ', 42) } // hello\n",
        );
        for (row, token, kind) in [
            (0, "package", Kind::Keyword),
            (1, "\"fmt\"", Kind::String),
            (2, "func", Kind::Keyword),
            (2, "main", Kind::Function),
            (2, "\"λ\"", Kind::String),
            (2, "'λ'", Kind::String),
            (2, "42", Kind::Number),
            (2, "// hello", Kind::Comment),
        ] {
            assert!(
                lines[row].spans.iter().any(|span| {
                    span.kind == kind && lines[row].text.get(span.bytes.clone()) == Some(token)
                }),
                "{token} should be {kind:?}"
            );
        }
    }

    #[test]
    fn typescript_builtin_types_are_not_literals() {
        let lines = highlight(
            "example.ts",
            "const x: number = 12; const y: string = 'hi';",
        );
        for word in ["number", "string"] {
            assert!(
                lines[0]
                    .spans
                    .iter()
                    .any(|s| s.kind == Kind::Type && &lines[0].text[s.bytes.clone()] == word)
            );
        }
        assert!(
            lines[0]
                .spans
                .iter()
                .any(|s| s.kind == Kind::Number && &lines[0].text[s.bytes.clone()] == "12")
        );
    }
    #[test]
    fn multiline_comments_strings_and_unicode_keep_byte_ranges() {
        let lines = highlight(
            "test.rs",
            "/* first\nλ second */\nfn hello() { let s = \"/* not comment */ λ\"; }\n",
        );
        assert!(
            lines[1]
                .spans
                .iter()
                .any(|s| s.kind == Kind::Comment && s.bytes.start == 0)
        );
        assert!(lines[2].spans.iter().any(|s| s.kind == Kind::Function));
        assert!(lines[2].spans.iter().any(|s| s.kind == Kind::String));
        assert!(!lines[2].spans.iter().any(|s| s.kind == Kind::Comment));
        for line in &lines {
            for span in &line.spans {
                assert!(line.text.get(span.bytes.clone()).is_some());
            }
        }
    }
    #[test]
    fn tla_spec_uses_syntax_colors_without_changing_source_text() {
        let source = r#"---- MODULE Capacity ----
CONSTANT Limit
Capacity(n) == IF n = 2 THEN "λ" ELSE "full" \* keep the specification
(* state
   invariant *)
====
"#;
        let lines = highlight("tla/Capacity.tla", source);
        for (row, word, kind) in [
            (1, "CONSTANT", Kind::Keyword),
            (2, "IF", Kind::Keyword),
            (2, "2", Kind::Number),
            (2, "\"λ\"", Kind::String),
            (2, "\\* keep the specification", Kind::Comment),
            (4, "   invariant *)", Kind::Comment),
        ] {
            assert!(
                lines[row].spans.iter().any(|s| {
                    s.kind == kind && lines[row].text.get(s.bytes.clone()) == Some(word)
                }),
                "{word} should be {kind:?}"
            );
        }
        assert!(
            lines
                .iter()
                .map(|line| line.text.as_str())
                .eq(source.lines())
        );
    }

    #[test]
    fn unsupported_text_is_preserved_without_fake_tokens() {
        let lines = highlight("readme.unknown-repo-city-format", "# fn fake()\nλ");
        assert_eq!(lines[1].text, "λ");
        assert!(lines.iter().all(|l| l.spans.is_empty()));
    }
}
