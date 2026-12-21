use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
};
use windows::Win32::Foundation::ERROR_BUFFER_OVERFLOW;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6, SOCKET_ADDRESS,
};

unsafe fn ip(addr: &SOCKET_ADDRESS) -> Option<IpAddr> {
    let p = addr.lpSockaddr;
    let len = usize::try_from(addr.iSockaddrLength).ok()?;
    if p.is_null() || len < size_of::<u16>() {
        return None;
    }
    unsafe {
        match (*p).sa_family {
            AF_INET if len >= size_of::<SOCKADDR_IN>() => Some(
                Ipv4Addr::from(
                    (*p.cast::<SOCKADDR_IN>())
                        .sin_addr
                        .S_un
                        .S_addr
                        .to_ne_bytes(),
                )
                .into(),
            ),
            AF_INET6 if len >= size_of::<SOCKADDR_IN6>() => {
                Some(Ipv6Addr::from((*p.cast::<SOCKADDR_IN6>()).sin6_addr.u.Byte).into())
            }
            _ => None,
        }
    }
}

type Addresses = HashMap<u32, Vec<(&'static str, String)>>;
pub(super) fn addresses() -> Addresses {
    let mut map = Addresses::new();
    let mut bytes = 15 * 1024u32;
    for _ in 0..3 {
        if bytes == 0 || bytes > 8 * 1024 * 1024 {
            return map;
        }
        let mut storage = vec![0u64; (bytes as usize).div_ceil(8)];
        let mut next = storage.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST;
        let rc = unsafe {
            GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(next), &mut bytes)
        };
        if rc == ERROR_BUFFER_OVERFLOW.0 {
            continue;
        }
        if rc != 0 {
            return map;
        }
        unsafe {
            while let Some(adapter) = next.as_ref() {
                next = adapter.Next;
                let index = adapter.Anonymous1.Anonymous.IfIndex;
                let key = if index == 0 {
                    adapter.Ipv6IfIndex
                } else {
                    index
                };
                let rows = map.entry(key).or_default();
                let mut local = adapter.FirstUnicastAddress;
                while let Some(a) = local.as_ref() {
                    if let Some(address) = ip(&a.Address) {
                        let label = if address.is_ipv4() {
                            "IPv4 地址"
                        } else {
                            "IPv6 地址"
                        };
                        let len = a.OnLinkPrefixLength;
                        let max_len = if address.is_ipv4() { 32 } else { 128 };
                        let text = if len <= max_len {
                            format!("{address}/{len}")
                        } else {
                            address.to_string()
                        };
                        rows.push((label, text));
                    }
                    local = a.Next;
                }
                let mut gateway = adapter.FirstGatewayAddress;
                while let Some(g) = gateway.as_ref() {
                    if let Some(address) = ip(&g.Address) {
                        rows.push(("默认网关", address.to_string()));
                    }
                    gateway = g.Next;
                }
                let mut dns = adapter.FirstDnsServerAddress;
                while let Some(d) = dns.as_ref() {
                    if let Some(address) = ip(&d.Address) {
                        rows.push(("DNS 服务器", address.to_string()));
                    }
                    dns = d.Next;
                }
            }
        }
        break;
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn socket_addresses_require_valid_length() {
        let mut raw = SOCKADDR_IN {
            sin_family: AF_INET,
            ..Default::default()
        };
        raw.sin_addr.S_un.S_addr = u32::from_ne_bytes([192, 0, 2, 12]);
        let mut a = SOCKET_ADDRESS {
            lpSockaddr: (&raw mut raw).cast(),
            iSockaddrLength: size_of_val(&raw) as i32,
        };
        assert_eq!(unsafe { ip(&a) }.unwrap().to_string(), "192.0.2.12");
        a.iSockaddrLength = 2;
        assert!(unsafe { ip(&a) }.is_none());
        let mut raw6 = SOCKADDR_IN6 {
            sin6_family: AF_INET6,
            ..Default::default()
        };
        raw6.sin6_addr.u.Byte = Ipv6Addr::LOCALHOST.octets();
        let addr6 = SOCKET_ADDRESS {
            lpSockaddr: (&raw mut raw6).cast(),
            iSockaddrLength: size_of_val(&raw6) as i32,
        };
        assert_eq!(unsafe { ip(&addr6) }.unwrap().to_string(), "::1");
    }
}
