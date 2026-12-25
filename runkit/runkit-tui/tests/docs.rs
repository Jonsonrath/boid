//! The manual page and the shell completions name the options and commands of `--help`, no more
//! and no fewer. What the completions offer in a shell is checked by `tests/completions.sh`.

use std::collections::BTreeSet;
use std::process::Command;

const MAN: &str = include_str!("../../man/runkit.1");
const BASH: &str = include_str!("../../completions/runkit.bash");
const ZSH: &str = include_str!("../../completions/_runkit");
const FISH: &str = include_str!("../../completions/runkit.fish");

type Set = BTreeSet<String>;

fn help() -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_runkit"))
        .arg("--help")
        .output()
        .expect("start runkit");
    String::from_utf8(out.stdout).expect("UTF-8")
}

/// Every `--name` and `-X` in `text`.
fn options(text: &str) -> Set {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .filter(|w| {
            let name = w.trim_start_matches('-');
            match w.len() - name.len() {
                1 => name.len() == 1,
                2 => !name.is_empty(),
                _ => false,
            }
        })
        .map(str::to_owned)
        .collect()
}

/// Lines of the manual page without font changes and escapes.
fn plain(text: &str) -> String {
    ["\\fB", "\\fI", "\\fR"]
        .iter()
        .fold(text.to_owned(), |t, font| t.replace(font, ""))
        .replace("\\-", "-")
}

fn section(name: &str) -> String {
    let (_, rest) = MAN
        .split_once(&format!(".SH {name}\n"))
        .unwrap_or_else(|| panic!("no section {name}"));
    plain(rest.split(".SH ").next().expect("a section"))
}

/// The tag of each entry: the line after `.TP`, without the request that sets its font.
fn tags(text: &str) -> Vec<String> {
    text.split(".TP\n")
        .skip(1)
        .filter_map(|e| e.lines().next())
        .map(|l| l.trim_start_matches(".BR ").to_owned())
        .collect()
}

/// The command names of the help: the first word of the lines indented by two.
fn commands(help: &str) -> Set {
    let (_, rest) = help.split_once("\nCommands").expect("commands");
    let text = rest.split("\nOptions:").next().expect("a list");
    text.lines()
        .filter(|l| l.starts_with("  ") && !l.starts_with("   "))
        .filter_map(|l| l.split_whitespace().next())
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_manual_page_names_the_options_and_commands_of_the_help() {
    let help = help();
    let listed: Set = tags(&section("COMMANDS"))
        .iter()
        .filter_map(|t| t.split_whitespace().next())
        .map(str::to_owned)
        .collect();
    assert_eq!(listed, commands(&help));
    // every option has its place: in the tag of its command, or an entry under OPTIONS
    let tagged = tags(&section("COMMANDS")).join("\n") + &tags(&section("OPTIONS")).join("\n");
    assert_eq!(options(&tagged), options(&help));
    // and the text names none that the help does not know
    let all = section("COMMANDS") + &section("OPTIONS");
    assert_eq!(options(&all), options(&help));
}

#[test]
fn the_completions_name_the_options_and_commands_of_the_help() {
    let help = help();
    let long = |s: Set| -> Set { s.into_iter().filter(|o| o.starts_with("--")).collect() };
    let want = long(options(&help));
    let code = |s: &str| -> String {
        s.lines()
            .filter(|l| !l.trim_start().starts_with('#'))
            .map(|l| format!("{l}\n"))
            .collect()
    };
    for (shell, text) in [("bash", BASH), ("zsh", ZSH)] {
        assert_eq!(long(options(&code(text))), want, "{shell}");
    }
    // fish writes long options as `-l NAME`
    let fish: Set = FISH
        .lines()
        .filter(|l| l.starts_with("complete "))
        .filter_map(|l| l.split_once(" -l "))
        .filter_map(|(_, rest)| rest.split_whitespace().next())
        .map(|name| format!("--{name}"))
        .collect();
    let mut fish_want = want.clone();
    fish_want.remove("--no-log"); // offered as a word after the name, not as an option
    assert_eq!(fish, fish_want, "fish");
    assert!(FISH.contains("echo --no-log"), "fish offers --no-log");
    for command in commands(&help) {
        for (shell, text) in [("bash", BASH), ("zsh", ZSH), ("fish", FISH)] {
            let found = code(text)
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|w| w == command);
            assert!(found, "{shell} does not offer {command}");
        }
    }
}
