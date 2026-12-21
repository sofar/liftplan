// SPDX-License-Identifier: GPL-3.0-or-later
//! Byte transports for loom drivers.
//!
//! A driver says which transport it uses (`serial`, `tcp`, or `udp`). Rust
//! does the actual I/O. The worker loop only needs to read bytes (with a
//! timeout) and write bytes. So the [`Transport`] trait has those two
//! operations. To add a new interface, such as raw USB HID, write one more
//! `impl Transport`.

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::time::Duration;

use serialport::{DataBits, Parity, StopBits};

use super::options::{OptionSpec, OptionType, OptionValue};

/// Which transport a driver speaks over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportKind {
    Serial,
    Tcp,
    Udp,
}

impl TransportKind {
    pub fn parse(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "tcp" => TransportKind::Tcp,
            "udp" => TransportKind::Udp,
            _ => TransportKind::Serial,
        }
    }

    /// Which connection target the UI must ask for with this transport.
    pub fn target(self) -> TargetKind {
        match self {
            TransportKind::Serial => TargetKind::Device,
            TransportKind::Tcp | TransportKind::Udp => TargetKind::HostPort,
        }
    }

    /// Options the transport itself adds to the config form. The `baud` option
    /// starts with the driver's declared default.
    pub fn base_options(self, baud_default: u32) -> Vec<OptionSpec> {
        match self {
            TransportKind::Serial => vec![OptionSpec {
                key: "baud".to_string(),
                label: "Baud rate".to_string(),
                ty: OptionType::Number {
                    min: Some(300.0),
                    max: Some(1_000_000.0),
                },
                default: OptionValue::Number(baud_default as f64),
            }],
            TransportKind::Tcp | TransportKind::Udp => Vec::new(),
        }
    }
}

/// How the UI should ask for the connection target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    /// A serial device path, chosen from the available ports.
    Device,
    /// A network host and port.
    HostPort,
}

/// The connection target the user selected.
#[derive(Debug, Clone)]
pub struct ConnTarget {
    pub device: String,
    pub host: String,
    pub port: u16,
}

impl Default for ConnTarget {
    fn default() -> Self {
        ConnTarget {
            device: String::new(),
            host: "127.0.0.1".to_string(),
            port: 0,
        }
    }
}

impl ConnTarget {
    /// A readable label for the target of the active transport.
    pub fn label(&self, kind: TransportKind) -> String {
        match kind.target() {
            TargetKind::Device => self.device.clone(),
            TargetKind::HostPort => format!("{}:{}", self.host, self.port),
        }
    }
}

/// Serial line settings that users don't usually change in the UI. They are
/// read from the driver's `config` table.
#[derive(Debug, Clone, Copy)]
pub struct SerialParams {
    pub data_bits: DataBits,
    pub parity: Parity,
    pub stop_bits: StopBits,
}

impl Default for SerialParams {
    fn default() -> Self {
        SerialParams {
            data_bits: DataBits::Eight,
            parity: Parity::None,
            stop_bits: StopBits::One,
        }
    }
}

/// A byte transport the worker reads from and writes to.
///
/// `read` returns `Ok(0)` when no data arrived within the timeout. `Ok(0)`
/// never means end of stream. A closed connection is reported as an error.
pub trait Transport {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize>;
    fn write_all(&mut self, data: &[u8]) -> std::io::Result<()>;
}

struct SerialTransport(Box<dyn serialport::SerialPort>);

impl Transport for SerialTransport {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.0.read(buf) {
            Ok(n) => Ok(n),
            Err(ref e) if e.kind() == ErrorKind::TimedOut => Ok(0),
            Err(e) => Err(e),
        }
    }
    fn write_all(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.0.write_all(data)
    }
}

struct StreamTransport(TcpStream);

impl Transport for StreamTransport {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.0.read(buf) {
            // A real zero-length read on a stream means the peer closed it.
            Ok(0) => Err(std::io::Error::new(
                ErrorKind::ConnectionReset,
                "connection closed by peer",
            )),
            Ok(n) => Ok(n),
            Err(ref e) if e.kind() == ErrorKind::TimedOut || e.kind() == ErrorKind::WouldBlock => {
                Ok(0)
            }
            Err(e) => Err(e),
        }
    }
    fn write_all(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.0.write_all(data)
    }
}

struct DatagramTransport(UdpSocket);

impl Transport for DatagramTransport {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.0.recv(buf) {
            Ok(n) => Ok(n),
            Err(ref e) if e.kind() == ErrorKind::TimedOut || e.kind() == ErrorKind::WouldBlock => {
                Ok(0)
            }
            Err(e) => Err(e),
        }
    }
    fn write_all(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.0.send(data).map(|_| ())
    }
}

/// How long a TCP connect may take per resolved address.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a network write may block before it is reported as an error.
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);

/// Resolve a host:port target. Port 0 and empty results are rejected.
fn resolve(target: &ConnTarget) -> std::io::Result<Vec<SocketAddr>> {
    if target.port == 0 {
        return Err(std::io::Error::new(
            ErrorKind::InvalidInput,
            "no port set (port 0 is not a valid target)",
        ));
    }
    let addrs: Vec<SocketAddr> = (target.host.as_str(), target.port)
        .to_socket_addrs()?
        .collect();
    if addrs.is_empty() {
        return Err(std::io::Error::new(
            ErrorKind::NotFound,
            format!("could not resolve host {:?}", target.host),
        ));
    }
    Ok(addrs)
}

/// Connect to the first address that answers. Each try is limited by
/// [`CONNECT_TIMEOUT`]. Returns the last error if none connect.
fn connect_tcp(addrs: &[SocketAddr]) -> std::io::Result<TcpStream> {
    let mut last_err = None;
    for addr in addrs {
        match TcpStream::connect_timeout(addr, CONNECT_TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::new(ErrorKind::NotFound, "no addresses")))
}

/// Bind a local UDP socket on a free port, in the same address family as
/// `peer`. This way both IPv4 and IPv6 targets work.
fn bind_udp_for(peer: &SocketAddr) -> std::io::Result<UdpSocket> {
    let local: SocketAddr = match peer {
        SocketAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, 0).into(),
        SocketAddr::V6(_) => (Ipv6Addr::UNSPECIFIED, 0).into(),
    };
    UdpSocket::bind(local)
}

/// Open the transport the driver asked for, to the user's target.
pub fn open(
    kind: TransportKind,
    target: &ConnTarget,
    baud: u32,
    serial: SerialParams,
    timeout: Duration,
) -> std::io::Result<Box<dyn Transport>> {
    match kind {
        TransportKind::Serial => {
            let port = serialport::new(&target.device, baud)
                .data_bits(serial.data_bits)
                .parity(serial.parity)
                .stop_bits(serial.stop_bits)
                .timeout(timeout)
                .open()
                .map_err(std::io::Error::other)?;
            Ok(Box::new(SerialTransport(port)))
        }
        TransportKind::Tcp => {
            let stream = connect_tcp(&resolve(target)?)?;
            stream.set_read_timeout(Some(timeout))?;
            stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
            let _ = stream.set_nodelay(true);
            Ok(Box::new(StreamTransport(stream)))
        }
        TransportKind::Udp => {
            let peer = resolve(target)?[0];
            let socket = bind_udp_for(&peer)?;
            socket.connect(peer)?;
            socket.set_read_timeout(Some(timeout))?;
            socket.set_write_timeout(Some(WRITE_TIMEOUT))?;
            Ok(Box::new(DatagramTransport(socket)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(host: &str, port: u16) -> ConnTarget {
        ConnTarget {
            device: String::new(),
            host: host.to_string(),
            port,
        }
    }

    #[test]
    fn port_zero_is_rejected() {
        let err = resolve(&target("127.0.0.1", 0)).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::InvalidInput);
    }

    #[test]
    fn udp_binds_the_target_family() {
        let v4: SocketAddr = "127.0.0.1:9".parse().unwrap();
        assert!(bind_udp_for(&v4).unwrap().local_addr().unwrap().is_ipv4());
        let v6: SocketAddr = "[::1]:9".parse().unwrap();
        // IPv6 may be off on the test host. Only check it when bind works.
        if let Ok(sock) = bind_udp_for(&v6) {
            assert!(sock.local_addr().unwrap().is_ipv6());
        }
    }
}
