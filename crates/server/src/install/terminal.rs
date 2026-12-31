use std::{
    fs::File,
    io::{self, ErrorKind, IsTerminal},
    net::Ipv4Addr,
};

use cliclack::{StringCursor, Theme, ThemeState};

use super::InstallError;
use crate::public_ip::{check_unfinished_ip, parse_public_ip};

const QUESTION: &str = "Public IPv4 address of this server";

/// Shows questions without symbols and frames.
struct PlainTheme;

impl Theme for PlainTheme {
    fn format_header(&self, _state: &ThemeState, prompt: &str) -> String {
        format!("{prompt}\n")
    }

    fn format_input(&self, state: &ThemeState, cursor: &StringCursor) -> String {
        match state {
            ThemeState::Active | ThemeState::Error(_) => {
                let input = self.cursor_with_style(cursor, &self.input_style(state));
                format!("> {input}\n")
            }
            ThemeState::Submit | ThemeState::Cancel => format!("> {cursor}\n"),
        }
    }

    fn format_placeholder(&self, state: &ThemeState, cursor: &StringCursor) -> String {
        match state {
            ThemeState::Active | ThemeState::Error(_) => {
                let placeholder = self.cursor_with_style(cursor, &self.placeholder_style(state));
                format!("> {placeholder}\n")
            }
            ThemeState::Submit | ThemeState::Cancel => ">\n".to_owned(),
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

pub(super) fn ask_for_address(
    explanation: &str,
    default: Option<Ipv4Addr>,
) -> Result<Ipv4Addr, InstallError> {
    cliclack::set_theme(PlainTheme);

    let mut question = cliclack::input(format!("{QUESTION}\n{explanation}"))
        // leaves an empty answer to `check_answer` because `cliclack` has its own text for it
        .required(false)
        .validate_interactively(|text: &String| check_unfinished_ip(text))
        .validate_on_enter(|text: &String| check_answer(text));
    if let Some(address) = default {
        let address = address.to_string();
        question = question.placeholder(&address).default_input(&address);
    }

    let answer: String = question.interact().map_err(|error| match error.kind() {
        ErrorKind::Interrupted => InstallError::Canceled,
        _ => io::Error::new(error.kind(), format!("can't read the answer: {error}")).into(),
    })?;
    parse_public_ip(&answer).map_err(|error| io::Error::other(error).into())
}

fn check_answer(text: &str) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err("Enter an address".to_owned());
    }

    parse_public_ip(text)
        .map(drop)
        .map_err(|error| error.to_string())
}
