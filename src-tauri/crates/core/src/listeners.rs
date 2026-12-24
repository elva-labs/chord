//! Which program listens on a port of this machine, to tell a server that
//! runs here from a tunnel or a proxy to one that does not.

use std::collections::BTreeSet;

/// Whether every process that listens on `port` here is Ollama's, and one
/// does. A process that cannot be looked at counts as another's.
pub(crate) fn only_ollama(port: u16) -> bool {
    let Some(names) = names(port) else {
        return false;
    };
    !names.is_empty()
        && names
            .iter()
            .all(|name| matches!(name.as_str(), "ollama" | "ollama.exe"))
}

/// The names of the processes that listen on `port`, None where one of them
/// cannot be told.
#[cfg(not(target_os = "linux"))]
fn names(port: u16) -> Option<BTreeSet<String>> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let pids: Vec<Pid> = pids(port)?.into_iter().map(Pid::from_u32).collect();
    let mut system = System::new().ok()?;
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        true,
        ProcessRefreshKind::nothing(),
    );
    pids.iter()
        .map(|pid| Some(system.process(*pid)?.name().to_string_lossy().into_owned()))
        .collect()
}

#[cfg(target_os = "macos")]
fn pids(port: u16) -> Option<BTreeSet<u32>> {
    use std::time::{Duration, Instant};
    let mut command = std::process::Command::new("/usr/sbin/lsof");
    command.args(["-nP", "-a", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-Fp"]);
    let deadline = Instant::now() + Duration::from_secs(2);
    let found = crate::short_lived::ShortLived::probe(command, deadline, None).ok()?;
    found
        .lines()
        .filter_map(|line| line.strip_prefix('p'))
        .map(|pid| pid.parse().ok())
        .collect()
}

/// The kernel lists each listening socket with its owner. Which process
/// holds it can be read of the user's own processes alone, so for another
/// user's, as the service Ollama's installer sets up, it is that user's
/// processes that are looked at: the socket is Ollama's where the user is
/// named for it and runs it.
#[cfg(target_os = "linux")]
fn names(port: u16) -> Option<BTreeSet<String>> {
    use std::fs;
    use std::os::unix::fs::MetadataExt;
    const LISTENING: &str = "0A";
    let mut sockets = Vec::new();
    for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
        for line in fs::read_to_string(table)
            .unwrap_or_default()
            .lines()
            .skip(1)
        {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let (Some(local), Some(state)) = (fields.get(1), fields.get(3)) else {
                continue;
            };
            let on = local
                .rsplit_once(':')
                .and_then(|(_, port)| u16::from_str_radix(port, 16).ok());
            if *state == LISTENING && on == Some(port) {
                let owner: u32 = fields.get(7)?.parse().ok()?;
                sockets.push((owner, format!("socket:[{}]", fields.get(9)?)));
            }
        }
    }
    let processes: Vec<_> = fs::read_dir("/proc")
        .ok()?
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().parse::<u32>().is_ok())
        .filter_map(|entry| {
            let name = fs::read_to_string(entry.path().join("comm")).ok()?;
            Some((
                entry.metadata().ok()?.uid(),
                name.trim().to_owned(),
                entry.path(),
            ))
        })
        .collect();
    // SAFETY: geteuid has no arguments and cannot fail.
    let own = unsafe { libc::geteuid() };
    let mut names = BTreeSet::new();
    for (owner, socket) in sockets {
        let holds = |path: &std::path::Path| {
            fs::read_dir(path.join("fd")).is_ok_and(|mut files| {
                files.any(|file| {
                    file.and_then(|file| fs::read_link(file.path()))
                        .is_ok_and(|link| link.as_os_str() == socket.as_str())
                })
            })
        };
        let holders: Vec<&String> = processes
            .iter()
            .filter(|(_, _, path)| holds(path))
            .map(|(_, name, _)| name)
            .collect();
        if holders.is_empty() {
            let service = owner != own
                && user_named(owner).as_deref() == Some("ollama")
                && processes
                    .iter()
                    .any(|(user, name, _)| *user == owner && name == "ollama");
            if !service {
                return None;
            }
            names.insert("ollama".to_owned());
        }
        names.extend(holders.into_iter().cloned());
    }
    Some(names)
}

#[cfg(target_os = "linux")]
fn user_named(id: u32) -> Option<String> {
    let users = std::fs::read_to_string("/etc/passwd").ok()?;
    users.lines().find_map(|line| {
        let mut fields = line.split(':');
        let name = fields.next()?;
        (fields.nth(1)?.parse() == Ok(id)).then(|| name.to_owned())
    })
}

#[cfg(windows)]
fn pids(port: u16) -> Option<BTreeSet<u32>> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
    let mut found = BTreeSet::new();
    // A port is kept in network order in the low half of its field.
    let on = |field: u32| u16::from_be(field as u16) == port;
    for row in rows::<MIB_TCPROW_OWNER_PID>(AF_INET)? {
        if on(row.dwLocalPort) {
            found.insert(row.dwOwningPid);
        }
    }
    for row in rows::<MIB_TCP6ROW_OWNER_PID>(AF_INET6)? {
        if on(row.dwLocalPort) {
            found.insert(row.dwOwningPid);
        }
    }
    Some(found)
}

/// The listening sockets of one address family. `T` is the row the system
/// writes for that family, after a count of them.
#[cfg(windows)]
fn rows<T: Copy>(family: u16) -> Option<Vec<T>> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, TCP_TABLE_OWNER_PID_LISTENER,
    };
    let mut size = 0u32;
    // The table may grow between the call that sizes it and the next.
    for _ in 0..5 {
        let mut table = vec![0u32; (size as usize).div_ceil(4)];
        let room = if table.is_empty() {
            std::ptr::null_mut()
        } else {
            table.as_mut_ptr().cast()
        };
        // SAFETY: `room` holds `size` bytes, or is null where that is 0.
        let status = unsafe {
            GetExtendedTcpTable(
                room,
                &mut size,
                0,
                u32::from(family),
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if status == 0 && !table.is_empty() {
            let count = table[0] as usize;
            let bytes = &table[1..];
            if count * std::mem::size_of::<T>() > std::mem::size_of_val(bytes) {
                return None;
            }
            // SAFETY: the rows follow the count, are made of `u32`s and
            // bytes, and `count` of them fit in the table.
            return Some(
                (0..count)
                    .map(|at| unsafe { bytes.as_ptr().cast::<T>().add(at).read_unaligned() })
                    .collect(),
            );
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listener_that_is_not_ollama_is_told_by_its_name() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let names = names(port).expect("this process can be looked at");
        assert_eq!(names.len(), 1, "{names:?}");
        assert!(!only_ollama(port));
    }
}
