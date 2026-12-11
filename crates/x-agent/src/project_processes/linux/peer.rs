//! Observe the reverse TCP tuple in the local kernel table, then prove that
//! its accepted socket inode is held by a member of the retained child group.
//! A listening port or an HTTP response alone is not ownership evidence.

use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};

use crate::cancellation::Cancellation;

const MAX_TABLE_BYTES: usize = 4 * 1024 * 1024;
const MAX_PROCESSES: usize = 32768;
const MAX_GROUP_FDS: usize = 65536;
const ACCEPT_TIMEOUT: Duration = Duration::from_millis(500);

fn canonical(address: SocketAddr) -> SocketAddr {
    match address {
        SocketAddr::V6(v6) => match v6.ip().to_ipv4_mapped() {
            Some(ip) => SocketAddr::new(IpAddr::V4(ip), v6.port()),
            None => address,
        },
        _ => address,
    }
}

fn decode_address(field: &str) -> Option<SocketAddr> {
    let (host, port) = field.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    let address = match host.len() {
        8 => IpAddr::V4(Ipv4Addr::from(
            u32::from_str_radix(host, 16).ok()?.to_ne_bytes(),
        )),
        32 => {
            let mut bytes = [0; 16];
            for (index, chunk) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                chunk.copy_from_slice(
                    &u32::from_str_radix(host.get(index * 8..index * 8 + 8)?, 16)
                        .ok()?
                        .to_ne_bytes(),
                );
            }
            IpAddr::V6(Ipv6Addr::from(bytes))
        }
        _ => return None,
    };
    Some(canonical(SocketAddr::new(address, port)))
}

fn inode_in_table(
    table: &str,
    local: SocketAddr,
    remote: SocketAddr,
) -> Result<Option<u64>, String> {
    let mut found = None;
    for row in table.lines().skip(1) {
        let fields: Vec<_> = row.split_whitespace().take(10).collect();
        if fields.len() < 10 {
            return Err("Could not interpret the kernel TCP ownership table".into());
        }
        if fields[3] != "01"
            || decode_address(fields[1]) != Some(local)
            || decode_address(fields[2]) != Some(remote)
        {
            continue;
        }
        let inode: u64 = fields[9]
            .parse()
            .map_err(|_| "Could not interpret the accepted TCP socket identity")?;
        // Before accept(), the reverse tuple may exist but has no userspace
        // file descriptor. Wait for the socket to be assigned an inode.
        if inode == 0 {
            continue;
        }
        if found.replace(inode).is_some() {
            return Err("The accepted TCP socket identity is ambiguous".into());
        }
    }
    Ok(found)
}

fn accepted_inode(local: SocketAddr, remote: SocketAddr) -> Result<Option<u64>, String> {
    let mut found = None;
    for path in ["/proc/net/tcp", "/proc/net/tcp6"] {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) if path.ends_with("tcp6") && error.kind() == ErrorKind::NotFound => continue,
            Err(_) => return Err("Kernel TCP ownership evidence is unavailable".into()),
        };
        let mut data = String::new();
        file.take((MAX_TABLE_BYTES + 1) as u64)
            .read_to_string(&mut data)
            .map_err(|_| "Could not read kernel TCP ownership evidence")?;
        if data.len() > MAX_TABLE_BYTES {
            return Err("Kernel TCP ownership evidence exceeds its inspection limit".into());
        }
        if let Some(inode) = inode_in_table(&data, local, remote)?
            && found.replace(inode).is_some()
        {
            return Err("The accepted TCP socket identity is ambiguous".into());
        }
    }
    Ok(found)
}

fn group_of(pid: i32) -> i32 {
    // SAFETY: getpgid reads the kernel process group for a positive observed PID.
    unsafe { libc::getpgid(pid) }
}

fn group_holds_inode(
    group: i32,
    inode: u64,
    stop: &Cancellation,
    deadline: Instant,
) -> Result<bool, String> {
    let expected = format!("socket:[{inode}]");
    let mut processes = 0;
    let mut fds = 0;
    let entries = fs::read_dir("/proc").map_err(|_| "Process ownership evidence is unavailable")?;
    for entry in entries {
        stop.check()?;
        if Instant::now() >= deadline {
            return Ok(false);
        }
        let entry = entry.map_err(|_| "Could not enumerate process ownership")?;
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<i32>().ok())
        else {
            continue;
        };
        processes += 1;
        if processes > MAX_PROCESSES {
            return Err("Process ownership inspection exceeded its limit".into());
        }
        if pid <= 0 || group_of(pid) != group {
            continue;
        }
        let entries = match fs::read_dir(entry.path().join("fd")) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(_) => return Err("Could not inspect the owned process's socket descriptors".into()),
        };
        for fd in entries {
            stop.check()?;
            if Instant::now() >= deadline {
                return Ok(false);
            }
            fds += 1;
            if fds > MAX_GROUP_FDS {
                return Err("Socket descriptor ownership inspection exceeded its limit".into());
            }
            let fd = fd.map_err(|_| "Could not enumerate owned socket descriptors")?;
            match fs::read_link(fd.path()) {
                Ok(link) if link == Path::new(&expected) && group_of(pid) == group => {
                    return Ok(true);
                }
                Ok(_) => {}
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(_) => return Err("Could not inspect owned socket descriptor identity".into()),
            }
        }
    }
    Ok(false)
}

pub(super) fn owned_peer(
    stream: &TcpStream,
    pid: u32,
    stop: &Cancellation,
) -> Result<bool, String> {
    let group = i32::try_from(pid).map_err(|_| "Invalid owned process identity")?;
    if group <= 0 || group_of(group) != group {
        return Ok(false);
    }
    let local = canonical(stream.peer_addr().map_err(|_| "No TCP peer identity")?);
    let remote = canonical(stream.local_addr().map_err(|_| "No TCP client identity")?);
    let deadline = Instant::now() + ACCEPT_TIMEOUT;
    while Instant::now() < deadline {
        stop.check()?;
        if let Some(inode) = accepted_inode(local, remote)?
            && group_holds_inode(group, inode, stop, deadline)?
        {
            // Re-read the reverse tuple after descriptor inspection so a
            // closed/replaced connection cannot reuse the earlier evidence.
            return Ok(accepted_inode(local, remote)? == Some(inode) && group_of(group) == group);
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_address_decoder_matches_native_kernel_word_order() {
        let v4 = u32::from_ne_bytes([127, 0, 0, 1]);
        assert_eq!(
            decode_address(&format!("{v4:08X}:1234")),
            Some("127.0.0.1:4660".parse().unwrap())
        );
        let v6 = Ipv6Addr::LOCALHOST
            .octets()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bytes| format!("{:08X}", u32::from_ne_bytes(*bytes)))
            .collect::<String>();
        assert_eq!(
            decode_address(&format!("{v6}:1234")),
            Some("[::1]:4660".parse().unwrap())
        );
        assert_eq!(decode_address("garbage"), None);
    }

    #[test]
    fn reverse_tuple_requires_established_userspace_inode_and_rejects_ambiguity() {
        let v4 = u32::from_ne_bytes([127, 0, 0, 1]);
        let row = |state: &str, inode: u64| {
            format!("0: {v4:08X}:1111 {v4:08X}:2222 {state} 0:0 0:0 0 1000 0 {inode}")
        };
        let local = "127.0.0.1:4369".parse().unwrap();
        let remote = "127.0.0.1:8738".parse().unwrap();
        for (state, inode, expected) in [("01", 0, None), ("0A", 99, None), ("01", 99, Some(99))] {
            assert_eq!(
                inode_in_table(&format!("header\n{}", row(state, inode)), local, remote).unwrap(),
                expected
            );
        }
        assert!(
            inode_in_table(
                &format!("header\n{}\n{}", row("01", 99), row("01", 100)),
                local,
                remote
            )
            .is_err()
        );
    }

    #[test]
    fn real_foreign_accepted_socket_cannot_satisfy_owned_group() {
        use crate::harness::process::ProjectGroup;
        use std::net::TcpListener;
        use std::process::{Command, Stdio};

        let stop = Cancellation::default();
        let mut command = Command::new("python3");
        command
            .args(["-c", "import time; time.sleep(30)"])
            .stdout(Stdio::null());
        let mut child = ProjectGroup::spawn(&mut command, &stop).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (_foreign, _) = listener.accept().unwrap();
        assert!(!owned_peer(&client, child.pid(), &stop).unwrap());
    }
}
