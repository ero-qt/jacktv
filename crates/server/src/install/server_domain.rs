use std::{
    io,
    net::{IpAddr, Ipv4Addr},
    time::Duration,
};

use tokio::{
    runtime, select,
    signal::unix::{SignalKind, signal},
    time::sleep,
};

use super::{
    InstallError, Print,
    settings_files::remove_quotes,
    terminal::{ask_for_domain, ask_for_subdomain, can_ask},
};
use crate::{
    domain::{Domain, DomainError, NO_SUBDOMAIN, parse_domain},
    system::{LocalSystem, System},
};

const LOOKUP_INTERVAL: Duration = Duration::from_secs(5);

/// `A` record that the domain needs.
#[derive(Debug, PartialEq)]
pub(super) struct DnsRecord {
    pub(super) domain: Domain,
    /// Name at the DNS provider, or the whole domain if the subdomain isn't known.
    name: String,
}

#[derive(Debug, PartialEq)]
enum Choice {
    Use(Domain),
    UseAddress,
    Ask,
}

/// Finds the domain in the option or the saved settings. Only asks for the domain on the first run.
pub(super) fn find_domain(
    domain: Option<Domain>,
    saved: Option<&str>,
    is_first_run: bool,
    print: Print,
) -> Result<Option<DnsRecord>, InstallError> {
    let choice = choose(domain, saved, is_first_run && can_ask()).map_err(|error| {
        io::Error::other(format!(
            "can't use the saved domain: {error}, add '--domain <DOMAIN>'"
        ))
    })?;

    match choice {
        Choice::Use(domain) => Ok(Some(DnsRecord {
            name: domain.to_string(),
            domain,
        })),
        Choice::UseAddress => Ok(None),
        Choice::Ask => ask(print),
    }
}

fn choose(
    domain: Option<Domain>,
    saved: Option<&str>,
    can_ask: bool,
) -> Result<Choice, DomainError> {
    if let Some(domain) = domain {
        return Ok(Choice::Use(domain));
    }

    match saved.map(remove_quotes) {
        Some(saved) if !saved.is_empty() => parse_domain(saved).map(Choice::Use),
        _ if can_ask => Ok(Choice::Ask),
        _ => Ok(Choice::UseAddress),
    }
}

fn ask(print: Print) -> Result<Option<DnsRecord>, InstallError> {
    let Some(domain) = ask_for_domain()? else {
        return Ok(None);
    };
    let subdomain = ask_for_subdomain(&domain)?;

    let record = create_record(&domain, &subdomain).map_err(io::Error::other)?;
    print(&format!("Address: https://{}", record.domain));
    Ok(Some(record))
}

fn create_record(domain: &Domain, subdomain: &str) -> Result<DnsRecord, DomainError> {
    let full_name = domain.with_subdomain(subdomain)?;
    let name = full_name
        .as_str()
        .strip_suffix(&format!(".{domain}"))
        .unwrap_or(NO_SUBDOMAIN)
        .to_owned();

    Ok(DnsRecord {
        domain: full_name,
        name,
    })
}

/// Waits until the domain only resolves to the server's address. Without a terminal, it only looks
/// the domain up once and returns an error with the record.
pub(super) fn check_dns(
    record: &DnsRecord,
    public_ip: Ipv4Addr,
    print: Print,
) -> Result<(), InstallError> {
    let runtime = runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;

    let result = runtime.block_on(async {
        let look_up = async || LocalSystem.find_addresses(record.domain.as_str()).await;
        if !can_ask() {
            return match find_problem(record, public_ip, look_up().await) {
                Some(problem) => {
                    let message = format!(
                        "{} has to resolve to {public_ip}\n\n{problem}",
                        record.domain
                    );
                    Err(io::Error::other(message).into())
                }
                None => Ok(()),
            };
        }

        // also ignores Ctrl+C after the wait because tokio never removes the handler, so `install`
        // finishes the changes that it has started
        let mut interrupt = signal(SignalKind::interrupt())?;
        select! {
            () = wait_for_dns(record, public_ip, look_up, print) => Ok(()),
            _ = interrupt.recv() => Err(InstallError::Canceled),
        }
    });

    // ends without the last lookup because it can take several seconds after Ctrl+C
    runtime.shutdown_background();
    result
}

async fn wait_for_dns(
    record: &DnsRecord,
    public_ip: Ipv4Addr,
    look_up: impl AsyncFn() -> io::Result<Vec<IpAddr>>,
    print: Print<'_>,
) {
    let mut last_problem = None;

    while let Some(problem) = find_problem(record, public_ip, look_up().await) {
        if last_problem.as_ref() != Some(&problem) {
            print(&format!(
                "\n{problem}\n\nWaiting for {} to resolve to {public_ip}",
                record.domain
            ));
            last_problem = Some(problem);
        }
        sleep(LOOKUP_INTERVAL).await;
    }
}

/// Describes what has to change in the domain's DNS settings.
fn find_problem(
    record: &DnsRecord,
    public_ip: Ipv4Addr,
    addresses: io::Result<Vec<IpAddr>>,
) -> Option<String> {
    let domain = &record.domain;
    let (mut addresses, error) = match addresses {
        Ok(addresses) => (addresses, None),
        Err(error) => (Vec::new(), Some(error)),
    };
    // sorts the addresses because DNS servers change their order with each answer
    addresses.sort();
    addresses.dedup();
    let has_public_ip = addresses.contains(&IpAddr::V4(public_ip));

    let mut problems = Vec::new();
    if !has_public_ip {
        problems.push(describe_record(record, public_ip));
    }
    if let Some(error) = error.filter(|error| !is_missing_name(error)) {
        problems.push(format!("Can't look up {domain}: {error}"));
    }
    let mut other_addresses = Vec::new();
    for address in addresses {
        match address {
            IpAddr::V4(address) if address == public_ip => {}
            address if address.is_loopback() => problems.push(format!(
                "Remove {domain} from '/etc/hosts' because it resolves to {address} on this server."
            )),
            IpAddr::V4(address) if has_public_ip => problems.push(format!(
                "Remove the A record with the value {address} because it leads to another server."
            )),
            IpAddr::V6(address) if has_public_ip => problems.push(format!(
                "Remove the AAAA record with the value {address} because Caddy only listens on \
                 IPv4."
            )),
            // the addresses of a proxy aren't in the user's DNS settings
            address => other_addresses.push(format!("  {address}")),
        }
    }
    if !other_addresses.is_empty() {
        problems.push(format!(
            "{domain} resolves to:\n\n{}\n\nTurn off your DNS provider's proxy if it's on.",
            other_addresses.join("\n")
        ));
    }

    (!problems.is_empty()).then(|| problems.join("\n\n"))
}

fn describe_record(record: &DnsRecord, public_ip: Ipv4Addr) -> String {
    let width = record.name.len().max("Name".len());

    format!(
        "Add this DNS record:\n\n  \
           Type   {:width$}   Value\n  \
           A      {:width$}   {public_ip}",
        "Name", record.name
    )
}

/// Checks whether the DNS server answered that the name or its addresses don't exist.
fn is_missing_name(error: &io::Error) -> bool {
    let error = error.to_string();

    // compares the texts of glibc because `io::Error` doesn't have the code from `getaddrinfo`
    [
        "Name or service not known",
        "No address associated with hostname",
    ]
    .iter()
    .any(|text| error.ends_with(text))
}

#[cfg(test)]
mod tests {
    mod choice;
    mod dns;
}
