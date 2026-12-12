//! Certificates for the phone page.
//!
//! Phones only allow camera access over https. No official authority gives out
//! certificates for a computer in a shop, so every register has its own. The
//! authority is kept for years and can be installed on a phone once; the
//! certificate it signs is made anew whenever the address of this computer
//! changes. The authority is limited to local addresses, so it is useless for
//! imitating real websites, even if its key would ever leak.
use crate::db::{e2s, Res};
use rcgen::{
    BasicConstraints, CertificateParams, CidrSubnet, DnType, ExtendedKeyUsagePurpose, GeneralSubtree, IsCa, Issuer, KeyPair,
    KeyUsagePurpose, NameConstraints,
};
use sha2::{Digest, Sha256};
use std::net::Ipv4Addr;
use std::path::Path;

/// The fixed address of the register; see `mdns.rs`.
pub const HOST: &str = "kassa.local";

pub struct Authority {
    key: KeyPair,
    /// What a phone installs.
    pub der: Vec<u8>,
}

fn valid(p: &mut CertificateParams, days: i64) {
    use chrono::Datelike;
    let day = |offset| {
        let d = chrono::Utc::now() + chrono::Duration::days(offset);
        rcgen::date_time_ymd(d.year(), d.month() as u8, d.day() as u8)
    };
    // Yesterday, because the clock of an old register is often a bit off.
    p.not_before = day(-1);
    p.not_after = day(days);
}

impl Authority {
    pub fn load(dir: &Path) -> Res<Authority> {
        let (key_file, der_file) = (dir.join("authority-key.pem"), dir.join("authority.crt"));
        if let (Ok(key), Ok(der)) = (std::fs::read_to_string(&key_file), std::fs::read(&der_file)) {
            if let Ok(key) = KeyPair::from_pem(&key) {
                return Ok(Authority { key, der });
            }
        }
        let key = KeyPair::generate().map_err(e2s)?;
        let mut p = Self::params(&key)?;
        valid(&mut p, 3650);
        let der = p.self_signed(&key).map_err(e2s)?.der().to_vec();
        std::fs::create_dir_all(dir).map_err(e2s)?;
        std::fs::write(&key_file, key.serialize_pem()).map_err(e2s)?;
        std::fs::write(&der_file, &der).map_err(e2s)?;
        Ok(Authority { key, der })
    }

    /// Unique per register, so that two of them can be told apart on a phone.
    pub fn name(&self) -> String {
        name(&self.key)
    }

    fn params(key: &KeyPair) -> Res<CertificateParams> {
        let mut p = CertificateParams::new(vec![]).map_err(e2s)?;
        p.distinguished_name = rcgen::DistinguishedName::new();
        p.distinguished_name.push(DnType::CommonName, name(key));
        p.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        p.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let ip = |a, b, c, d, bits| GeneralSubtree::IpAddress(CidrSubnet::from_v4_prefix([a, b, c, d], bits));
        p.name_constraints = Some(NameConstraints {
            permitted_subtrees: vec![
                GeneralSubtree::DnsName("local".into()),
                ip(10, 0, 0, 0, 8),
                ip(172, 16, 0, 0, 12),
                ip(192, 168, 0, 0, 16),
                ip(169, 254, 0, 0, 16),
            ],
            excluded_subtrees: vec![],
        });
        Ok(p)
    }

    /// Certificate and key in PEM for the server. Apple accepts at most 825 days.
    pub fn issue(&self, addresses: &[Ipv4Addr]) -> Res<(Vec<u8>, Vec<u8>)> {
        let names: Vec<String> = [HOST.to_string()]
            .into_iter()
            .chain(addresses.iter().filter(|a| a.is_private() || a.is_link_local()).map(Ipv4Addr::to_string))
            .collect();
        let mut p = CertificateParams::new(names).map_err(e2s)?;
        p.distinguished_name = rcgen::DistinguishedName::new();
        p.distinguished_name.push(DnType::CommonName, HOST);
        p.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        p.use_authority_key_identifier_extension = true;
        valid(&mut p, 390);
        let key = KeyPair::generate().map_err(e2s)?;
        let issuer = Issuer::new(Self::params(&self.key)?, &self.key);
        let cert = p.signed_by(&key, &issuer).map_err(e2s)?;
        Ok((cert.pem().into_bytes(), key.serialize_pem().into_bytes()))
    }
}

fn name(key: &KeyPair) -> String {
    let hash = Sha256::digest(key.public_key_raw());
    format!("KassaSystem {:02X}{:02X}", hash[0], hash[1])
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer, ServerName};
    use std::sync::Arc;

    /// Does a phone that trusts `authority` accept this server as `host`?
    fn accepts(authority: &[u8], server: &(Vec<u8>, Vec<u8>), host: &str) -> Result<(), String> {
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mut roots = rustls::RootCertStore::empty();
        roots.add(CertificateDer::from(authority.to_vec())).map_err(e2s)?;
        let client = rustls::ClientConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .map_err(e2s)?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let chain = CertificateDer::pem_slice_iter(&server.0).collect::<Result<Vec<_>, _>>().map_err(e2s)?;
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(e2s)?
            .with_no_client_auth()
            .with_single_cert(chain, PrivateKeyDer::from_pem_slice(&server.1).map_err(e2s)?)
            .map_err(e2s)?;
        let mut c = rustls::ClientConnection::new(Arc::new(client), ServerName::try_from(host.to_string()).map_err(e2s)?).map_err(e2s)?;
        let mut s = rustls::ServerConnection::new(Arc::new(config)).map_err(e2s)?;
        while c.is_handshaking() || s.is_handshaking() {
            let mut wire = vec![];
            while c.wants_write() {
                c.write_tls(&mut wire).map_err(e2s)?;
            }
            let mut r = wire.as_slice();
            while !r.is_empty() {
                s.read_tls(&mut r).map_err(e2s)?;
                s.process_new_packets().map_err(e2s)?;
            }
            let mut wire = vec![];
            while s.wants_write() {
                s.write_tls(&mut wire).map_err(e2s)?;
            }
            let mut r = wire.as_slice();
            while !r.is_empty() {
                c.read_tls(&mut r).map_err(e2s)?;
                c.process_new_packets().map_err(e2s)?;
            }
        }
        Ok(())
    }

    #[test]
    fn a_phone_trusts_the_register_and_nothing_else() {
        let dir = std::env::temp_dir().join(format!("kassa-cert-{}", std::process::id()));
        let first = Authority::load(&dir).unwrap();
        let address = [Ipv4Addr::new(192, 168, 1, 20), Ipv4Addr::new(8, 8, 8, 8)];
        let server = first.issue(&address).unwrap();
        accepts(&first.der, &server, "kassa.local").unwrap();
        accepts(&first.der, &server, "192.168.1.20").unwrap();
        assert!(accepts(&first.der, &server, "192.168.1.21").is_err());
        assert!(accepts(&first.der, &server, "8.8.8.8").is_err());

        // After a restart on another address the installed authority still counts.
        let again = Authority::load(&dir).unwrap();
        assert_eq!(first.der, again.der);
        accepts(&first.der, &again.issue(&[Ipv4Addr::new(10, 0, 0, 5)]).unwrap(), "10.0.0.5").unwrap();

        // Not usable for real websites.
        let key = KeyPair::generate().unwrap();
        let issuer = Issuer::new(Authority::params(&first.key).unwrap(), &first.key);
        let mut fake = CertificateParams::new(vec!["example.com".into()]).unwrap();
        valid(&mut fake, 100);
        let fake = fake.signed_by(&key, &issuer).unwrap();
        let fake = (fake.pem().into_bytes(), key.serialize_pem().into_bytes());
        assert!(accepts(&first.der, &fake, "example.com").unwrap_err().contains("NameConstraint"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
