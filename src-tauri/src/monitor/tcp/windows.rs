use super::{HashMap, HashSet, Reading};
use super::super::network_rates;
use std::{mem::{offset_of, size_of}, ptr};
use windows_sys::Win32::{
    Foundation::ERROR_INSUFFICIENT_BUFFER,
    NetworkManagement::IpHelper::*,
    Networking::WinSock::{AF_INET, AF_INET6, IN6_ADDR, IN6_ADDR_0},
};

#[derive(PartialEq, Eq, Hash)]
enum Socket {
    V4(u32, u32, u32, u32),
    V6([u8;16], u32, u32, [u8;16], u32, u32),
}

impl Socket {
    // Query only counters that Windows already collects. Never enable EStats.
    fn counters(&self) -> Option<(u64, u64)> {
        let mut enabled = 0u8;
        let mut data = TCP_ESTATS_DATA_ROD_v0::default();
        let out = ptr::from_mut(&mut data).cast::<u8>();
        let size = size_of::<TCP_ESTATS_DATA_ROD_v0>() as u32;
        let status = match *self {
            Self::V4(local, port, remote, peer) => {
                let row = MIB_TCPROW_LH {
                    Anonymous: MIB_TCPROW_LH_0 { State:MIB_TCP_STATE_ESTAB },
                    dwLocalAddr:local, dwLocalPort:port, dwRemoteAddr:remote, dwRemotePort:peer,
                };
                unsafe { GetPerTcpConnectionEStats(&row, TcpConnectionEstatsData, &mut enabled, 0, 1,
                    ptr::null_mut(), 0, 0, out, 0, size) }
            }
            Self::V6(local, scope, port, remote, other, peer) => {
                let row = MIB_TCP6ROW {
                    State:MIB_TCP_STATE_ESTAB,
                    LocalAddr:IN6_ADDR{u:IN6_ADDR_0{Byte:local}}, dwLocalScopeId:scope, dwLocalPort:port,
                    RemoteAddr:IN6_ADDR{u:IN6_ADDR_0{Byte:remote}}, dwRemoteScopeId:other, dwRemotePort:peer,
                };
                unsafe { GetPerTcp6ConnectionEStats(&row, TcpConnectionEstatsData, &mut enabled, 0, 1,
                    ptr::null_mut(), 0, 0, out, 0, size) }
            }
        };
        (status == 0 && enabled == 1).then_some((data.DataBytesIn, data.DataBytesOut))
    }
}

fn sockets(family: u16, mut visit: impl FnMut(u32, Socket)) -> Option<()> {
    let mut bytes = 0;
    for _ in 0..3 {
        if bytes > 8 * 1024 * 1024 { return None; }
        let mut buffer = vec![0u32; (bytes as usize).div_ceil(4)];
        let dest = if bytes == 0 { ptr::null_mut() } else { buffer.as_mut_ptr().cast() };
        let status = unsafe {
            GetExtendedTcpTable(dest, &mut bytes, 0, family.into(), TCP_TABLE_OWNER_PID_ALL, 0)
        };
        if status == ERROR_INSUFFICIENT_BUFFER { continue; }
        if status != 0 { return None; }
        let count = *buffer.first()? as usize;
        // Both native row types use only integer fields and have u32 alignment.
        // Validate the count and the platform-specific table offset before reading.
        let base = buffer.as_ptr().cast::<u8>();
        let available = (buffer.len() * 4).min(bytes as usize);
        if family == AF_INET {
            let offset = offset_of!(MIB_TCPTABLE_OWNER_PID, table);
            if count > available.checked_sub(offset)? / size_of::<MIB_TCPROW_OWNER_PID>() { return None; }
            let rows = unsafe { std::slice::from_raw_parts(base.add(offset).cast::<MIB_TCPROW_OWNER_PID>(), count) };
            for row in rows {
                if row.dwState == MIB_TCP_STATE_ESTAB as u32 {
                    visit(row.dwOwningPid, Socket::V4(row.dwLocalAddr, row.dwLocalPort, row.dwRemoteAddr, row.dwRemotePort));
                }
            }
        } else {
            let offset = offset_of!(MIB_TCP6TABLE_OWNER_PID, table);
            if count > available.checked_sub(offset)? / size_of::<MIB_TCP6ROW_OWNER_PID>() { return None; }
            let rows = unsafe { std::slice::from_raw_parts(base.add(offset).cast::<MIB_TCP6ROW_OWNER_PID>(), count) };
            for row in rows {
                if row.dwState == MIB_TCP_STATE_ESTAB as u32 {
                    visit(row.dwOwningPid, Socket::V6(row.ucLocalAddr, row.dwLocalScopeId, row.dwLocalPort,
                        row.ucRemoteAddr, row.dwRemoteScopeId, row.dwRemotePort));
                }
            }
        }
        return Some(());
    }
    None
}

#[derive(Default)]
pub(crate) struct Collector {
    previous: HashMap<(u32, Socket), (u64, u64)>,
}

impl Collector {
    pub fn sample(&mut self, stable: &HashSet<u32>, seconds: Option<f64>) -> Option<HashMap<u32, Reading>> {
        let previous = std::mem::take(&mut self.previous);
        let mut values = HashMap::<u32, Reading>::new();
        let mut remaining = 1024;
        for family in [AF_INET, AF_INET6] {
            sockets(family, |pid, socket| {
                if pid == 0 { return; }
                let mut rates = (None, None);
                if remaining > 0 {
                    remaining -= 1;
                    if let Some(bytes) = socket.counters() {
                        let key = (pid, socket);
                        if stable.contains(&pid) {
                            rates = network_rates(previous.get(&key).copied(), bytes, seconds);
                        }
                        self.previous.insert(key, bytes);
                    }
                }
                values.entry(pid).or_default().record(rates);
            })?;
        }
        Some(values)
    }
}
