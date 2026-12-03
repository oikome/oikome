// Copyright 2025 The Oikome Authors
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Network permissions declared by a plugin package. Values are names only,
//! never credentials.

use serde::{Deserialize, Serialize};

/// One credential id and the domains to which the node may send it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NetworkSecret {
    pub id: String,
    pub domains: Vec<String>,
}

/// The HTTPS domains a package asks to reach and its secret bindings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NetworkDeclaration {
    pub domains: Vec<String>,
    #[serde(default)]
    pub secrets: Vec<NetworkSecret>,
}

impl NetworkDeclaration {
    /// Whether this package declares `domain`.
    pub fn allows(&self, domain: &str) -> bool {
        self.domains.iter().any(|allowed| allowed == domain)
    }

    /// Whether this package may use secret `id` for `domain`.
    pub fn secret_allows(&self, id: &str, domain: &str) -> bool {
        self.secrets
            .iter()
            .any(|secret| secret.id == id && secret.domains.iter().any(|d| d == domain))
    }

    /// Every distinct `(secret id, domain)` binding.
    pub fn bindings(&self) -> Vec<NetworkSecret> {
        let mut out = Vec::new();
        for secret in &self.secrets {
            for domain in &secret.domains {
                out.push(NetworkSecret {
                    id: secret.id.clone(),
                    domains: vec![domain.clone()],
                });
            }
        }
        out.sort();
        out.dedup();
        out
    }
}

/// A manifest domain: an exact lowercase DNS name, not a URL, IP or pattern.
pub fn valid_network_domain(domain: &str) -> bool {
    !domain.is_empty()
        && domain.len() <= 253
        && domain.contains('.')
        && domain.is_ascii()
        && domain
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-'))
        && domain.split('.').all(|part| {
            !part.is_empty() && part.len() <= 63 && !part.starts_with('-') && !part.ends_with('-')
        })
        && domain != "localhost"
        && domain.parse::<std::net::IpAddr>().is_err()
        // URL parsers read a name ending in a number, such as `1.2.3`, as an
        // IPv4 address. No top-level domain is all digits.
        && !domain
            .rsplit('.')
            .next()
            .is_some_and(|last| last.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::valid_network_domain;

    #[test]
    fn a_network_domain_is_an_exact_name_not_an_address() {
        assert!(valid_network_domain("api.notion.com"));
        assert!(valid_network_domain(
            "prod-files-secure.s3.us-west-2.amazonaws.com"
        ));
        for refused in [
            "",
            "localhost",
            "notion",
            "API.notion.com",
            "*.notion.com",
            "127.0.0.1",
            "1.2.3",
            "10.0.0.010",
            "-a.com",
            "a..com",
            "api.notion.com:443",
        ] {
            assert!(!valid_network_domain(refused), "{refused}");
        }
    }
}
