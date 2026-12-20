use std::{net::IpAddr, time::Duration};

use async_trait::async_trait;
use url::Host;

use crate::{
    application::{
        asset::{ChannelTargetError, ChannelTargetValidator},
        mcp::{McpTargetError, McpTargetValidator},
    },
    domain::{asset::ProviderBaseUrl, mcp::McpRestBaseUrl},
};

/// Revalidates DNS on publication and every full snapshot reconciliation.
/// Provider clients must repeat this check when connecting; a management-time
/// check alone does not prevent DNS rebinding.
pub(crate) struct DnsChannelTargetValidator;

#[async_trait]
impl ChannelTargetValidator for DnsChannelTargetValidator {
    async fn validate(&self, target: &ProviderBaseUrl) -> Result<(), ChannelTargetError> {
        validate_outbound_url(target.url()).await
    }
}

#[async_trait]
impl McpTargetValidator for DnsChannelTargetValidator {
    async fn validate(&self, target: &McpRestBaseUrl) -> Result<(), McpTargetError> {
        validate_outbound_url(target.url())
            .await
            .map_err(|error| match error {
                ChannelTargetError::Rejected => McpTargetError::Rejected,
                ChannelTargetError::Unavailable => McpTargetError::Unavailable,
            })
    }
}

async fn validate_outbound_url(url: &url::Url) -> Result<(), ChannelTargetError> {
    let host = url.host().ok_or(ChannelTargetError::Rejected)?;
    let port = url
        .port_or_known_default()
        .ok_or(ChannelTargetError::Rejected)?;
    let allow_loopback = is_local_target(&host);
    match host {
        Host::Ipv4(address) => validate_ip(IpAddr::V4(address), allow_loopback),
        Host::Ipv6(address) => validate_ip(IpAddr::V6(address), allow_loopback),
        Host::Domain(domain) => {
            let lookup = tokio::time::timeout(
                Duration::from_secs(5),
                tokio::net::lookup_host((domain, port)),
            )
            .await
            .map_err(|_| ChannelTargetError::Unavailable)?
            .map_err(|_| ChannelTargetError::Unavailable)?;
            let mut found = false;
            for address in lookup {
                found = true;
                validate_ip(address.ip(), allow_loopback)?;
            }
            if found {
                Ok(())
            } else {
                Err(ChannelTargetError::Unavailable)
            }
        }
    }
}

fn is_local_target(host: &Host<&str>) -> bool {
    match host {
        Host::Domain(domain) => domain.eq_ignore_ascii_case("localhost"),
        Host::Ipv4(address) => address.is_loopback(),
        Host::Ipv6(address) => address.is_loopback(),
    }
}

pub(crate) fn validate_ip(address: IpAddr, allow_loopback: bool) -> Result<(), ChannelTargetError> {
    let allowed = match address {
        IpAddr::V4(address) => {
            (!address.is_loopback() || allow_loopback)
                && !address.is_unspecified()
                && !address.is_link_local()
                && !address.is_multicast()
                && !address.is_broadcast()
                && address != std::net::Ipv4Addr::new(169, 254, 169, 254)
                && address != std::net::Ipv4Addr::new(100, 100, 100, 200)
        }
        IpAddr::V6(address) => {
            if let Some(mapped) = address.to_ipv4_mapped() {
                return validate_ip(IpAddr::V4(mapped), allow_loopback);
            }
            (!address.is_loopback() || allow_loopback)
                && !address.is_unspecified()
                && !address.is_multicast()
                && (address.segments()[0] & 0xffc0) != 0xfe80
                && address != std::net::Ipv6Addr::new(0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254)
        }
    };
    if allowed {
        Ok(())
    } else {
        Err(ChannelTargetError::Rejected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolved_metadata_and_loopback_addresses_are_rejected() {
        assert_eq!(
            validate_ip("169.254.169.254".parse().expect("valid IP"), false),
            Err(ChannelTargetError::Rejected)
        );
        assert_eq!(
            validate_ip("127.0.0.1".parse().expect("valid IP"), false),
            Err(ChannelTargetError::Rejected)
        );
        assert_eq!(
            validate_ip("127.0.0.1".parse().expect("valid IP"), true),
            Ok(())
        );
        for address in ["100.100.100.200", "fd00:ec2::254"] {
            assert_eq!(
                validate_ip(address.parse().expect("valid IP"), false),
                Err(ChannelTargetError::Rejected),
                "DNS result must not bypass the metadata policy: {address}"
            );
        }
    }

    #[test]
    fn ipv4_mapped_loopback_cannot_bypass_the_policy() {
        assert_eq!(
            validate_ip("::ffff:127.0.0.1".parse().expect("valid IP"), false),
            Err(ChannelTargetError::Rejected)
        );
    }
}
