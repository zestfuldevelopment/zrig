//! RIG-PRIV-001, observed from the operating system. In a file of its own so
//! that no other test opens sockets in this process.
//!
//! It looks at chosen moments, so it would miss a connection that opened and
//! closed in between. It has to be repeated with a provider process, which
//! makes connections of its own.

mod support;

use support::running::start_with;
use support::{output, ready, submit, turn_with_tool};

/// Every internet socket of this process, one line each.
#[cfg(target_os = "linux")]
fn internet_sockets() -> Vec<String> {
    let mine: Vec<String> = std::fs::read_dir("/proc/self/fd")
        .unwrap()
        .filter_map(|entry| std::fs::read_link(entry.unwrap().path()).ok())
        .filter_map(|target| {
            Some(
                target
                    .to_str()?
                    .strip_prefix("socket:[")?
                    .strip_suffix(']')?
                    .to_owned(),
            )
        })
        .collect();
    let mut found = Vec::new();
    for table in ["tcp", "tcp6", "udp", "udp6"] {
        for line in std::fs::read_to_string(format!("/proc/self/net/{table}"))
            .unwrap()
            .lines()
            .skip(1)
        {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if mine.iter().any(|inode| inode == fields[9]) {
                let (address, port) = fields[1].split_once(':').unwrap();
                let address = u32::from_str_radix(address, 16)
                    .map(|raw| std::net::Ipv4Addr::from(raw.to_le_bytes()));
                let port = u16::from_str_radix(port, 16).unwrap();
                let state = if fields[3] == "0A" {
                    "LISTEN"
                } else {
                    fields[3]
                };
                found.push(format!(
                    "{table} {}:{port} {state}",
                    address.map_or(fields[1].into(), |ip| ip.to_string())
                ));
            }
        }
    }
    found
}

#[cfg(target_os = "macos")]
fn internet_sockets() -> Vec<String> {
    let pid = std::process::id().to_string();
    let output = std::process::Command::new("/usr/sbin/lsof")
        .args(["-nP", "-a", "-i", "-p", &pid])
        .output()
        .unwrap();
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .skip(1)
        .map(str::to_owned)
        .collect()
}

#[cfg(windows)]
fn internet_sockets() -> Vec<String> {
    let pid = std::process::id().to_string();
    let output = std::process::Command::new("netstat")
        .arg("-ano")
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| line.split_whitespace().last() == Some(&pid))
        .map(|line| line.replace("LISTENING", "LISTEN"))
        .collect()
}

/// One test, because every socket of the process counts.
#[tokio::test]
async fn a_running_host_opens_no_internet_socket_unless_asked() {
    let root = tempfile::tempdir().unwrap();
    // The runtime itself may hold sockets, for example to wake its poller.
    let before = internet_sockets();
    for loopback in [false, true] {
        let directory = root.path().join(loopback.to_string());
        let (tell, effects) = std::sync::mpsc::channel();
        let running = start_with(&directory, loopback, effects, move |effect| {
            let _ = tell.send(effect);
        })
        .await;
        let new = || -> Vec<String> {
            let now = internet_sockets();
            now.into_iter()
                .filter(|line| !before.contains(line))
                .collect()
        };
        let mut seen = vec![new()];
        let mut terminal = running.terminal();
        running.provider(ready());
        terminal
            .until("the run", |replica, _| {
                *replica.sync() == zrig_core::Sync::Live && replica.state().run.is_some()
            })
            .await;
        seen.push(new());
        let command = terminal.command("c1", submit("go"));
        terminal.commands.send(command).unwrap();
        running.provider(turn_with_tool());
        running.provider(output("x"));
        terminal.until_text("x").await;
        seen.push(new());
        println!("loopback {loopback}: {seen:?}");
        for new in seen {
            match running.server.port() {
                None => assert!(new.is_empty(), "{new:?}"),
                // The same observation does see a listener, on 127.0.0.1 only.
                Some(port) => {
                    assert_eq!(new.len(), 1, "{new:?}");
                    assert!(new[0].contains(&format!("127.0.0.1:{port}")), "{new:?}");
                    assert!(new[0].contains("LISTEN"), "{new:?}");
                }
            }
        }
        running.server.stop().await.unwrap();
    }
}
