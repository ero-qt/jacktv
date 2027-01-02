use std::{
    fs::File,
    io::{self, ErrorKind, IsTerminal},
    net::Ipv4Addr,
};

use cliclack::{Input, StringCursor, Theme, ThemeState};
use console::{Key, Term, style};

use super::InstallError;
use crate::{
    domain::{Domain, parse_domain},
    public_ip::{check_unfinished_ip, parse_public_ip},
};

const QUESTION: &str = "Public IPv4 address of this server";
const DEFAULT_SUBDOMAIN: &str = "jacktv";

/// Shows questions without symbols and frames.
struct PlainTheme;

impl Theme for PlainTheme {
    fn format_header(&self, _state: &ThemeState, prompt: &str) -> String {
        prompt.to_owned()
    }

    fn format_input(&self, state: &ThemeState, cursor: &StringCursor) -> String {
        match state {
            ThemeState::Active | ThemeState::Error(_) => {
                let input = self.cursor_with_style(cursor, &self.input_style(state));
                format!("{input}\n")
            }
            ThemeState::Submit | ThemeState::Cancel => format!("{cursor}\n"),
        }
    }

    fn format_placeholder(&self, state: &ThemeState, cursor: &StringCursor) -> String {
        match state {
            ThemeState::Active | ThemeState::Error(_) => {
                let placeholder = self.cursor_with_style(cursor, &self.placeholder_style(state));
                format!("{placeholder}\n")
            }
            ThemeState::Submit | ThemeState::Cancel => "\n".to_owned(),
        }
    }

    fn format_footer_with_message(&self, state: &ThemeState, message: &str) -> String {
        match state {
            ThemeState::Active => format!("{message}\n"),
            ThemeState::Error(error) => format!("{error}\n"),
            ThemeState::Submit | ThemeState::Cancel => String::new(),
        }
    }
}

/// Checks that there is a terminal for the question and the answer. Standard input can be a pipe
/// because `cliclack` then reads the answer from `/dev/tty`.
pub(super) fn can_ask() -> bool {
    io::stderr().is_terminal() && (io::stdin().is_terminal() || File::open("/dev/tty").is_ok())
}

/// Asks whether apt should install the packages. Returns `false` for Esc.
pub(super) fn ask_to_install(packages: &[&str]) -> Result<bool, InstallError> {
    let terminal = Term::stderr();
    terminal.write_line(&format!(
        "These packages are missing: {}",
        packages.join(", ")
    ))?;

    // doesn't use `cliclack` because it returns the same error for Esc and Ctrl+C
    let answer = choose_yes_or_no(&terminal, "Install them with apt?");
    terminal.write_line("")?;
    answer
}

/// Starts with yes. The arrow keys, Y and N only move the choice because Enter would otherwise
/// answer the next question after someone types `yes`.
fn choose_yes_or_no(terminal: &Term, question: &str) -> Result<bool, InstallError> {
    let mut is_yes = true;

    loop {
        let choice = |text, is_chosen| {
            let text = style(text).force_styling(true);
            if is_chosen { text.reverse() } else { text }
        };
        terminal.write_str(&format!(
            "\r{question} [{} / {}]",
            choice("Yes", is_yes),
            choice("No", !is_yes)
        ))?;

        match terminal.read_key_raw().map_err(answer_error)? {
            Key::Enter => return Ok(is_yes),
            Key::Char('y' | 'Y') => is_yes = true,
            Key::Char('n' | 'N') => is_yes = false,
            Key::ArrowLeft | Key::ArrowRight => is_yes = !is_yes,
            Key::Escape => return Ok(false),
            Key::CtrlC => return Err(InstallError::Canceled),
            _ => {}
        }
    }
}

pub(super) fn ask_for_address(
    explanation: &str,
    default: Option<Ipv4Addr>,
) -> Result<Ipv4Addr, InstallError> {
    let mut question = start_question(&format!("{QUESTION}\n{explanation}\n> "))
        .validate_interactively(|text: &String| check_unfinished_ip(text))
        .validate_on_enter(|text: &String| check_answer(text));
    if let Some(address) = default {
        let address = address.to_string();
        question = question.placeholder(&address).default_input(&address);
    }

    let answer = read_answer(&mut question)?;
    parse_public_ip(&answer).map_err(|error| io::Error::other(error).into())
}

/// Asks for a domain. Returns `None` for an empty answer.
pub(super) fn ask_for_domain() -> Result<Option<Domain>, InstallError> {
    let mut question = start_question("Domain (optional): ").validate_on_enter(|text: &String| {
        if text.trim().is_empty() {
            return Ok(());
        }
        parse_domain(text).map(drop)
    });

    let answer = read_answer(&mut question)?;
    if answer.trim().is_empty() {
        return Ok(None);
    }
    parse_domain(&answer)
        .map(Some)
        .map_err(|error| io::Error::other(error).into())
}

pub(super) fn ask_for_subdomain(domain: &Domain) -> Result<String, InstallError> {
    let domain = domain.clone();
    let mut question = start_question(&format!("Subdomain [{DEFAULT_SUBDOMAIN}]: "))
        .validate_on_enter(move |text: &String| {
            domain.with_subdomain(subdomain_or_default(text)).map(drop)
        });

    read_answer(&mut question).map(|answer| subdomain_or_default(&answer).to_owned())
}

fn subdomain_or_default(answer: &str) -> &str {
    match answer.trim() {
        "" => DEFAULT_SUBDOMAIN,
        subdomain => subdomain,
    }
}

fn start_question(text: &str) -> Input {
    cliclack::set_theme(PlainTheme);

    // accepts an empty answer because `cliclack` has its own error for it
    cliclack::input(text).required(false)
}

fn read_answer(question: &mut Input) -> Result<String, InstallError> {
    question.interact().map_err(|error| match error.kind() {
        ErrorKind::Interrupted => InstallError::Canceled,
        _ => answer_error(error).into(),
    })
}

fn answer_error(error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("can't read the answer: {error}"))
}

fn check_answer(text: &str) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err("Enter an address".to_owned());
    }

    parse_public_ip(text)
        .map(drop)
        .map_err(|error| error.to_string())
}
