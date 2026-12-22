//! RIG-PRIV-001, observed from the operating system. In a file of its own so
//! that no other test opens sockets in this process.
//!
//! This covers the listeners. The same check has to be repeated for a complete
//! host with a provider.

use zrig_host::listen::{Local, Loopback};
use zrig_proto::SessionId;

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

#[tokio::test]
async fn the_default_endpoint_opens_no_internet_socket() {
    let root = tempfile::tempdir().unwrap();
    // The runtime itself may hold sockets, for example to wake its poller.
    let before = internet_sockets();
    let _local = Local::bind(root.path(), &SessionId::new("s1").unwrap()).unwrap();
    assert_eq!(internet_sockets(), before);

    // The same observation does see a listener, and it is on 127.0.0.1 only.
    let loopback = Loopback::bind().await.unwrap();
    let after = internet_sockets();
    let new: Vec<_> = after.iter().filter(|line| !before.contains(line)).collect();
    println!("before: {before:?}\nwith loopback: {new:?}");
    assert_eq!(new.len(), 1);
    assert!(
        new[0].contains(&format!("127.0.0.1:{}", loopback.port().unwrap())),
        "{new:?}"
    );
    assert!(new[0].contains("LISTEN"), "{new:?}");
}
