use super::{index::lines, languages::normalize};
use std::{io, ops::Range, sync::OnceLock};
use syntect::parsing::{ParseState, ScopeStack, SyntaxDefinition, SyntaxReference, SyntaxSet};
use wenlan_model::drawing::ColorToken;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HighlightSpan {
    pub range: Range<usize>,
    pub color: ColorToken,
}

fn syntaxes() -> &'static SyntaxSet {
    static SET: OnceLock<SyntaxSet> = OnceLock::new();
    SET.get_or_init(two_face::syntax::extra_newlines)
}
/// The selector distinguishes a full bundled syntax from conservative lexical highlighting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrammarCoverage {
    Bundled,
    Related,
    Lexical,
    PlainText,
}
pub fn grammar_coverage(language: &str) -> GrammarCoverage {
    grammar(language).2
}

fn grammar(
    lang: &str,
) -> (
    &'static SyntaxSet,
    &'static SyntaxReference,
    GrammarCoverage,
) {
    let s = syntaxes();
    let lang = normalize(lang);
    let ext = match lang.as_str() {
        "rust" => "rs",
        "python" => "py",
        "javascript" => "js",
        "typescript" => "ts",
        "vbnet" => "vb",
        "fsharp" => "fs",
        "capnproto" => "capnp",
        "protobuf" => "proto",
        "kotlin" => "kt",
        "dockerfile" => "Dockerfile",
        "elixir" => "ex",
        "haskell" => "hs",
        "x86asm" => "nasm",
        "systemverilog" => "sv",
        "asciidoc" => "adoc",
        "applescript" => "applescript",
        "vim" => "vim",
        "scss" => "scss",
        "bash" | "shell" => "sh",
        "csharp" => "cs",
        "cpp" => "cpp",
        "markdown" => "md",
        "yaml" => "yml",
        "powershell" => "ps1",
        "latex" => "tex",
        "objectivec" => "m",
        "makefile" => "Makefile",
        l => l,
    };
    if matches!(lang.as_str(), "plaintext" | "") {
        return (s, s.find_syntax_plain_text(), GrammarCoverage::PlainText);
    }
    if let Some(syntax) = s
        .find_syntax_by_token(ext)
        .or_else(|| s.find_syntax_by_token(&lang))
    {
        return (s, syntax, GrammarCoverage::Bundled);
    }
    if lang == "powershell" {
        // The upstream PowerShell grammar uses Oniguruma features. This bundled grammar
        // implements comments, both here-string forms, variables, cmdlets and control flow in fancy-regex.
        static POWERSHELL: OnceLock<SyntaxSet> = OnceLock::new();
        let set = POWERSHELL.get_or_init(|| {
            let mut builder = syntect::parsing::SyntaxSetBuilder::new();
            builder.add(
                SyntaxDefinition::load_from_str(
                    include_str!("powershell.sublime-syntax"),
                    true,
                    None,
                )
                .expect("bundled PowerShell grammar is covered by registry tests"),
            );
            builder.build()
        });
        return (set, &set.syntaxes()[0], GrammarCoverage::Bundled);
    }
    let related = match lang.as_str() {
        "pgsql" | "n1ql" => "sql",
        "python-repl" => "py",
        "node-repl" => "js",
        "julia-repl" => "jl",
        "php-template" => "php",
        "erlang-repl" => "erl",
        "clojure-repl" => "clj",
        "arduino" | "processing" => "cpp",
        "glsl" => "c",
        "jboss-cli" => "sh",
        "mojolicious" => "perl",
        "scheme" | "hy" => "lisp",
        "scss" | "less" => "css",
        "vbscript" | "vbscript-html" => "vb",
        "objectivec" => "c",
        "gradle" => "groovy",
        "cal" => "pas",
        "objective-c" => "m",
        "shell" => "sh",
        _ => "",
    };
    if !related.is_empty()
        && let Some(syntax) = s.find_syntax_by_token(related)
    {
        return (s, syntax, GrammarCoverage::Related);
    }
    if super::languages::LANGUAGES.contains(&lang.as_str()) {
        // Exotic grammars still receive stateful quote, number and keyword spans. Their selector
        // advertises the lexical tier so a host can distinguish it from a language-specific grammar.
        static LEXICAL: OnceLock<SyntaxSet> = OnceLock::new();
        let set = LEXICAL.get_or_init(|| {
            let mut builder = syntect::parsing::SyntaxSetBuilder::new();
            let grammar =
                SyntaxDefinition::load_from_str(include_str!("lexical.sublime-syntax"), true, None)
                    .expect("bundled lexical grammar is validated by the registry test");
            builder.add(grammar);
            builder.build()
        });
        return (set, &set.syntaxes()[0], GrammarCoverage::Lexical);
    }
    (s, s.find_syntax_plain_text(), GrammarCoverage::PlainText)
}
fn color(stack: &ScopeStack) -> ColorToken {
    for s in stack.as_slice().iter().rev() {
        let s = s.build_string();
        let root = s.split('.').next().unwrap_or_default();
        if s.contains("macro") || s.contains("attribute") {
            return ColorToken::SyntaxMacro;
        }
        if s.starts_with("entity.name.function")
            || s.starts_with("support.function")
            || s.starts_with("variable.function")
        {
            return ColorToken::SyntaxFunction;
        }
        if s.starts_with("entity.name.type")
            || s.starts_with("support.type")
            || s.starts_with("support.class")
            || s.starts_with("storage.type.numeric")
            || s.starts_with("storage.type.primitive")
        {
            return ColorToken::SyntaxType;
        }
        match root {
            "keyword" | "storage" => return ColorToken::SyntaxKeyword,
            "string" => return ColorToken::SyntaxString,
            "comment" => return ColorToken::SyntaxComment,
            "constant" => return ColorToken::SyntaxNumber,
            "entity" | "support" => return ColorToken::SyntaxType,
            "invalid" => return ColorToken::Danger,
            _ => {}
        }
    }
    ColorToken::Text
}
#[derive(Clone)]
struct Cached {
    raw: String,
    end: ParseState,
    scopes: ScopeStack,
    spans: Vec<HighlightSpan>,
}
#[derive(Default)]
pub(crate) struct Cache {
    language: String,
    lines: Vec<Cached>,
}

impl Cache {
    pub fn update(&mut self, lang: &str, body: &str) -> io::Result<usize> {
        let spans = lines(body);
        let raw: Vec<_> = spans
            .iter()
            .filter(|l| l.start < l.next)
            .map(|l| &body[l.start..l.next])
            .collect();
        if self.language != lang {
            self.lines.clear();
            self.language = lang.to_owned();
        }
        let prefix = self
            .lines
            .iter()
            .zip(&raw)
            .take_while(|(a, b)| a.raw == **b)
            .count();
        if prefix == raw.len() && prefix == self.lines.len() {
            return Ok(0);
        }
        let suffix = self.lines[prefix..]
            .iter()
            .rev()
            .zip(raw[prefix..].iter().rev())
            .take_while(|(a, b)| a.raw == **b)
            .count();
        let mut old = self.lines.split_off(prefix);
        let (set, syntax, _) = grammar(lang);
        let mut state = self
            .lines
            .last()
            .map(|c| c.end.clone())
            .unwrap_or_else(|| ParseState::new(syntax));
        let mut scopes = self
            .lines
            .last()
            .map(|c| c.scopes.clone())
            .unwrap_or_default();
        let mut parsed = 0;
        for (i, line) in raw.iter().enumerate().skip(prefix) {
            let mut out: Vec<HighlightSpan> = Vec::new();
            let mut start = 0;
            let mut emit = |from: usize, to: usize, stack: &ScopeStack| {
                if from < to {
                    let mut color = color(stack);
                    if lang == "rust"
                        && color == ColorToken::SyntaxKeyword
                        && matches!(
                            &line[from..to],
                            "usize"
                                | "isize"
                                | "u8"
                                | "u16"
                                | "u32"
                                | "u64"
                                | "u128"
                                | "i8"
                                | "i16"
                                | "i32"
                                | "i64"
                                | "i128"
                                | "f32"
                                | "f64"
                                | "bool"
                                | "char"
                                | "str"
                        )
                    {
                        color = ColorToken::SyntaxType;
                    }
                    if lang == "rust"
                        && matches!(color, ColorToken::Text | ColorToken::SyntaxKeyword)
                    {
                        let trimmed = line.trim_start();
                        if (trimmed.starts_with("#[") || trimmed.starts_with("#!["))
                            && trimmed
                                .find(']')
                                .is_some_and(|end| to <= line.len() - trimmed.len() + end + 1)
                        {
                            color = ColorToken::SyntaxMacro;
                        }
                    }
                    if let Some(previous) = out.last_mut()
                        && previous.range.end == from
                        && previous.color == color
                    {
                        previous.range.end = to;
                    } else {
                        out.push(HighlightSpan {
                            range: from..to,
                            color,
                        })
                    }
                }
            };
            // Newline-sensitive grammars expect LF even when the author's line ends with bare CR.
            let canonical;
            let text: &str = if let Some(t) = line
                .strip_suffix("\r\n")
                .or_else(|| line.strip_suffix('\r'))
            {
                canonical = format!("{t}\n");
                &canonical
            } else {
                line
            };
            let content_len = line.trim_end_matches(['\n', '\r']).len();
            for (at, op) in state.parse_line(text, set).map_err(io::Error::other)? {
                let at = at.min(content_len);
                emit(start, at, &scopes);
                start = at;
                scopes.apply(&op).map_err(io::Error::other)?;
            }
            emit(start, content_len, &scopes);
            parsed += 1;
            self.lines.push(Cached {
                raw: (*line).into(),
                end: state.clone(),
                scopes: scopes.clone(),
                spans: out,
            });
            if i + 1 >= raw.len() - suffix {
                let remaining = raw.len() - i - 1;
                let old_boundary = old
                    .len()
                    .checked_sub(remaining + 1)
                    .and_then(|idx| old.get(idx));
                if old_boundary.is_some_and(|c| c.end == state && c.scopes == scopes) {
                    let tail = old.split_off(old.len() - remaining);
                    self.lines.extend(tail);
                    break;
                }
            }
        }
        Ok(parsed)
    }

    pub fn spans(&self, start: usize) -> Vec<HighlightSpan> {
        let mut at = start;
        let mut out = Vec::new();
        for l in &self.lines {
            out.extend(l.spans.iter().map(|s| HighlightSpan {
                range: at + s.range.start..at + s.range.end,
                color: s.color,
            }));
            at += l.raw.len();
        }
        out
    }

    pub fn line_spans(
        &self,
        line: usize,
        start: usize,
    ) -> impl Iterator<Item = HighlightSpan> + '_ {
        self.lines.get(line).into_iter().flat_map(move |cached| {
            cached.spans.iter().map(move |span| HighlightSpan {
                range: start + span.range.start..start + span.range.end,
                color: span.color,
            })
        })
    }
}
