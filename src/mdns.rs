//! Answers to "who is kassa.local?" on the local network (multicast DNS), so
//! that phones have an address that stays the same when the router gives this
//! computer another number. iPhones and recent Android phones support it.
use crate::certificate::HOST;
use socket2::{Domain, Protocol, Socket, Type};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};

const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const PORT: u16 = 5353;

fn encoded(host: &str) -> Vec<u8> {
    let mut out = vec![];
    for part in host.split('.') {
        out.push(part.len() as u8);
        out.extend(part.as_bytes());
    }
    out.push(0);
    out
}

/// The answer to a packet, if it asks for our name. `direct` is for simple
/// programs that expect an ordinary DNS answer.
fn answer(packet: &[u8], ip: Ipv4Addr, direct: bool) -> Option<Vec<u8>> {
    let word = |at: usize| Some(u16::from_be_bytes([*packet.get(at)?, *packet.get(at + 1)?]));
    if word(2)? & 0x8000 != 0 {
        return None; // an answer, not a question
    }
    let ours = encoded(HOST);
    let mut at = 12;
    let mut asked = None;
    for _ in 0..word(4)?.min(32) {
        // Names later in a packet may point back to an earlier one.
        let mut name = vec![];
        let (mut read, mut end, mut jumps) = (at, None, 0);
        loop {
            let len = *packet.get(read)? as usize;
            if len & 0xC0 == 0xC0 {
                end.get_or_insert(read + 2);
                read = (word(read)? & 0x3FFF) as usize;
                jumps += 1;
                if jumps > 8 {
                    return None;
                }
                continue;
            }
            name.extend(packet.get(read..read + 1 + len)?.iter().map(u8::to_ascii_lowercase));
            read += 1 + len;
            if len == 0 {
                break;
            }
            if name.len() > 255 {
                return None;
            }
        }
        at = end.unwrap_or(read);
        let kind = word(at)?;
        at += 4;
        packet.get(..at)?;
        if name == ours {
            asked = Some(kind);
            // Prefer the question for an IPv4 address.
            if kind == 1 || kind == 255 {
                break;
            }
        }
    }
    let kind: u16 = asked?;
    let class: u16 = if direct { 1 } else { 0x8001 }; // 0x8000: replaces older answers
    let mut a = ours.clone();
    a.extend([0, 1]);
    a.extend(class.to_be_bytes());
    a.extend(120u32.to_be_bytes());
    a.extend([0, 4]);
    a.extend(ip.octets());
    // "There is only an IPv4 address": saves phones from waiting for IPv6.
    let mut only = ours.clone();
    only.extend([0, 47]);
    only.extend(class.to_be_bytes());
    only.extend(120u32.to_be_bytes());
    only.extend((ours.len() as u16 + 3).to_be_bytes());
    only.extend(&ours);
    only.extend([0, 1, 0x40]);

    let wants_ip = kind == 1 || kind == 255;
    let mut out = vec![];
    out.extend(if direct { word(0)? } else { 0 }.to_be_bytes());
    out.extend([0x84, 0]);
    out.extend([0, direct as u8, 0, 1, 0, 0, 0, 1]);
    if direct {
        out.extend(&ours);
        out.extend(kind.to_be_bytes());
        out.extend([0, 1]);
    }
    let (first, second) = if wants_ip { (a, only) } else { (only, a) };
    out.extend(first);
    out.extend(second);
    Some(out)
}

fn open(addresses: &[Ipv4Addr]) -> std::io::Result<UdpSocket> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    // Windows itself and browsers listen here as well.
    s.set_reuse_address(true)?;
    s.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, PORT).into())?;
    s.set_multicast_ttl_v4(255)?;
    for a in addresses {
        let _ = s.join_multicast_v4(&GROUP, a);
        let _ = s.set_multicast_if_v4(a);
    }
    // The one that phones use goes last: answers leave through it.
    if let std::net::IpAddr::V4(ip) = crate::server::local_ip() {
        let _ = s.set_multicast_if_v4(&ip);
    }
    s.set_read_timeout(Some(std::time::Duration::from_secs(30)))?;
    Ok(s.into())
}

/// Runs until the program ends. Without it the page still works by number.
pub fn start() {
    let _ = std::thread::Builder::new().name("mdns".into()).spawn(|| loop {
        let addresses = crate::server::addresses();
        if let Ok(socket) = open(&addresses) {
            let mut buffer = [0; 4096];
            let mut checked = std::time::Instant::now();
            loop {
                if checked.elapsed().as_secs() >= 30 {
                    checked = std::time::Instant::now();
                    if crate::server::addresses() != addresses {
                        break;
                    }
                }
                match socket.recv_from(&mut buffer) {
                    Ok((len, SocketAddr::V4(from))) => {
                        let std::net::IpAddr::V4(ip) = crate::server::local_ip() else { continue };
                        if ip.is_loopback() {
                            continue;
                        }
                        let direct = from.port() != PORT;
                        if let Some(reply) = answer(&buffer[..len], ip, direct) {
                            let to = if direct { from } else { SocketAddrV4::new(GROUP, PORT) };
                            let _ = socket.send_to(&reply, to);
                        }
                    }
                    Ok(_) => {}
                    // Quiet for a while, or a network problem.
                    Err(_) => std::thread::sleep(std::time::Duration::from_millis(200)),
                }
            }
        } else {
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question(names: &[(&str, u16)]) -> Vec<u8> {
        let mut q = vec![0x12, 0x34, 0, 0, 0, names.len() as u8, 0, 0, 0, 0, 0, 0];
        for (n, kind) in names {
            q.extend(encoded(n));
            q.extend(kind.to_be_bytes());
            q.extend([0, 1]);
        }
        q
    }

    #[test]
    fn answers_only_to_its_own_name() {
        let ip = Ipv4Addr::new(192, 168, 1, 20);
        let a = answer(&question(&[("printer.local", 1), ("KASSA.local", 1)]), ip, false).unwrap();
        assert_eq!(&a[..12], &[0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 1]);
        assert!(a.windows(4).any(|w| w == ip.octets()));
        let direct = answer(&question(&[("kassa.local", 1)]), ip, true).unwrap();
        assert_eq!(&direct[..2], &[0x12, 0x34]);
        assert!(answer(&question(&[("printer.local", 1)]), ip, false).is_none());
        // For IPv6 the first record says that there is none.
        let v6 = answer(&question(&[("kassa.local", 28)]), ip, false).unwrap();
        assert_eq!(&v6[12 + 13..12 + 15], &[0, 47]);
    }

    #[test]
    fn survives_nonsense() {
        let ip = Ipv4Addr::LOCALHOST;
        let good = question(&[("kassa.local", 1)]);
        for cut in 0..good.len() {
            assert!(answer(&good[..cut], ip, false).is_none());
        }
        let mut looping = question(&[]);
        looping[5] = 1;
        looping.extend([0xC0, 12, 0, 1, 0, 1]);
        assert!(answer(&looping, ip, false).is_none());
        assert!(answer(&a_reply(), ip, false).is_none());
    }

    fn a_reply() -> Vec<u8> {
        let mut r = question(&[("kassa.local", 1)]);
        r[2] = 0x84;
        r
    }
}
