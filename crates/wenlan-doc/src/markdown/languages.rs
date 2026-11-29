//! Canonical language identifiers from the 192-grammar lowlight registry used by YanYe.
pub const LANGUAGES: &[&str] = &[
    "1c",
    "abnf",
    "accesslog",
    "actionscript",
    "ada",
    "angelscript",
    "apache",
    "applescript",
    "arcade",
    "arduino",
    "armasm",
    "asciidoc",
    "aspectj",
    "autohotkey",
    "autoit",
    "avrasm",
    "awk",
    "axapta",
    "bash",
    "basic",
    "bnf",
    "brainfuck",
    "c",
    "cal",
    "capnproto",
    "ceylon",
    "clean",
    "clojure",
    "clojure-repl",
    "cmake",
    "coffeescript",
    "coq",
    "cos",
    "cpp",
    "crmsh",
    "crystal",
    "csharp",
    "csp",
    "css",
    "d",
    "dart",
    "delphi",
    "diff",
    "django",
    "dns",
    "dockerfile",
    "dos",
    "dsconfig",
    "dts",
    "dust",
    "ebnf",
    "elixir",
    "elm",
    "erb",
    "erlang",
    "erlang-repl",
    "excel",
    "fix",
    "flix",
    "fortran",
    "fsharp",
    "gams",
    "gauss",
    "gcode",
    "gherkin",
    "glsl",
    "gml",
    "go",
    "golo",
    "gradle",
    "graphql",
    "groovy",
    "haml",
    "handlebars",
    "haskell",
    "haxe",
    "hsp",
    "http",
    "hy",
    "inform7",
    "ini",
    "irpf90",
    "isbl",
    "java",
    "javascript",
    "jboss-cli",
    "json",
    "julia",
    "julia-repl",
    "kotlin",
    "lasso",
    "latex",
    "ldif",
    "leaf",
    "less",
    "lisp",
    "livecodeserver",
    "livescript",
    "llvm",
    "lsl",
    "lua",
    "makefile",
    "markdown",
    "mathematica",
    "matlab",
    "maxima",
    "mel",
    "mercury",
    "mipsasm",
    "mizar",
    "mojolicious",
    "monkey",
    "moonscript",
    "n1ql",
    "nestedtext",
    "nginx",
    "nim",
    "nix",
    "node-repl",
    "nsis",
    "objectivec",
    "ocaml",
    "openscad",
    "oxygene",
    "parser3",
    "perl",
    "pf",
    "pgsql",
    "php",
    "php-template",
    "plaintext",
    "pony",
    "powershell",
    "processing",
    "profile",
    "prolog",
    "properties",
    "protobuf",
    "puppet",
    "purebasic",
    "python",
    "python-repl",
    "q",
    "qml",
    "r",
    "reasonml",
    "rib",
    "roboconf",
    "routeros",
    "rsl",
    "ruby",
    "ruleslanguage",
    "rust",
    "sas",
    "scala",
    "scheme",
    "scilab",
    "scss",
    "shell",
    "smali",
    "smalltalk",
    "sml",
    "sqf",
    "sql",
    "stan",
    "stata",
    "step21",
    "stylus",
    "subunit",
    "swift",
    "taggerscript",
    "tap",
    "tcl",
    "thrift",
    "tp",
    "twig",
    "typescript",
    "vala",
    "vbnet",
    "vbscript",
    "vbscript-html",
    "verilog",
    "vhdl",
    "vim",
    "wasm",
    "wren",
    "x86asm",
    "xl",
    "xml",
    "xquery",
    "yaml",
    "zephir",
];
pub const FIGURE_LANGUAGES: &[&str] = &["flow", "sequence", "mermaid", "math"];

pub fn normalize(input: &str) -> String {
    let folded = input.trim().to_ascii_lowercase();
    match folded.as_str() {
        "py" | "py3" => "python",
        "ts" => "typescript",
        "js" | "jsx" | "mjs" => "javascript",
        "rs" => "rust",
        "c++" | "cxx" => "cpp",
        "c#" | "cs" => "csharp",
        "ps1" => "powershell",
        "sh" | "zsh" => "bash",
        "yml" => "yaml",
        "md" => "markdown",
        "html" | "xhtml" => "xml",
        "txt" | "text" => "plaintext",
        "tex" => "latex",
        "rb" => "ruby",
        "kt" => "kotlin",
        "docker" => "dockerfile",
        _ => return folded,
    }
    .to_owned()
}

pub fn display_name(language: &str) -> String {
    if language.trim().eq_ignore_ascii_case("html") {
        return "HTML".into();
    }
    let id = normalize(language);
    match id.as_str() {
        "" | "plaintext" => "Plain Text",
        "typescript" => "TypeScript",
        "javascript" => "JavaScript",
        "cpp" => "C++",
        "csharp" => "C#",
        "fsharp" => "F#",
        "objectivec" => "Objective-C",
        "powershell" => "PowerShell",
        "graphql" => "GraphQL",
        "latex" => "LaTeX",
        "cmake" => "CMake",
        "ocaml" => "OCaml",
        "matlab" => "MATLAB",
        "coffeescript" => "CoffeeScript",
        "applescript" => "AppleScript",
        "actionscript" => "ActionScript",
        "vbnet" => "VB.NET",
        "vbscript" => "VBScript",
        "xquery" => "XQuery",
        "gcode" => "G-code",
        "pgsql" => "PostgreSQL",
        "xml" | "json" | "sql" | "yaml" | "css" | "php" | "vhdl" | "scss" | "http" | "ini"
        | "llvm" | "glsl" | "dos" | "dts" | "bnf" | "abnf" | "awk" | "qml" | "gml" | "sas"
        | "nsis" => return id.to_ascii_uppercase(),
        _ => {
            let mut chars = id.chars();
            return chars
                .next()
                .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
                .unwrap_or_default();
        }
    }
    .into()
}

const FREQUENT: &[&str] = &[
    "plaintext",
    "rust",
    "python",
    "javascript",
    "typescript",
    "cpp",
    "c",
    "java",
    "go",
    "sql",
    "json",
    "yaml",
    "bash",
    "html",
    "css",
];

pub fn suggestions(q: &str) -> Vec<&'static str> {
    let q = q.trim();
    if q.is_empty() {
        return FREQUENT
            .iter()
            .copied()
            .chain(
                LANGUAGES
                    .iter()
                    .chain(FIGURE_LANGUAGES)
                    .copied()
                    .filter(|name| !FREQUENT.contains(name)),
            )
            .collect();
    }
    // HTML has a distinct author-facing name but uses the XML highlighter.
    let q = if q.eq_ignore_ascii_case("html") {
        "html".into()
    } else {
        normalize(q)
    };
    let mut hits: Vec<_> = LANGUAGES
        .iter()
        .chain(FIGURE_LANGUAGES)
        .chain([&"html"])
        .copied()
        .filter_map(|name| {
            let mut letters = name.chars();
            let rank = if name == q {
                0
            } else if name.starts_with(&q) {
                1
            } else if q.chars().all(|c| letters.by_ref().any(|ch| ch == c)) {
                2
            } else {
                return None;
            };
            Some((rank, name.len(), name))
        })
        .collect();
    hits.sort_unstable();
    hits.into_iter().map(|(_, _, n)| n).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frequent_choices_lead_the_complete_unique_registry() {
        let all = suggestions(" ");
        assert!(all.starts_with(FREQUENT));
        assert_eq!(all.len(), LANGUAGES.len() + FIGURE_LANGUAGES.len() + 1);
        assert_eq!(
            all.iter().collect::<std::collections::HashSet<_>>().len(),
            all.len()
        );
        for name in ["HTML", "XML", "C++", "TypeScript"] {
            assert_eq!(display_name(suggestions(name)[0]), name);
        }
    }
}
