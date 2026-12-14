//! GitHub repository references and the canonical key T3 Code derives from a
//! checkout's origin (`repositoryIdentity.canonicalKey`, for example
//! `github.com/owner/name`, all lower case, as `t3_project_list` reports it).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Ssh,
    Https,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoRef {
    pub owner: String,
    pub name: String,
}

const HOST: &str = "github.com";

impl RepoRef {
    /// Accepts `owner/name`, `github.com/owner/name`,
    /// `https://github.com/owner/name(.git)`, `git@github.com:owner/name(.git)`
    /// and `ssh://git@github.com[:22]/owner/name(.git)`. Credentials in an
    /// HTTPS URL are dropped, never kept or echoed.
    pub fn parse(input: &str) -> Result<RepoRef, String> {
        let s = input.trim();
        if s.is_empty() {
            return Err("the repository is empty".into());
        }
        let path = if let Some(rest) = s.strip_prefix("git@") {
            let (host, path) = rest
                .split_once(':')
                .ok_or_else(|| format!("'{s}' is not an SSH remote (git@host:owner/name)"))?;
            expect_host(host)?;
            path
        } else if let Some((scheme, rest)) = s.split_once("://") {
            let scheme = scheme.to_ascii_lowercase();
            if !matches!(scheme.as_str(), "https" | "http" | "ssh" | "git+ssh") {
                return Err(format!("unsupported URL scheme '{scheme}'"));
            }
            let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
            let host = authority.rsplit('@').next().unwrap_or(authority);
            let host = match host.split_once(':') {
                Some((h, port)) if scheme.ends_with("ssh") && port == "22" => h,
                Some(_) => return Err("a port is not supported in the repository URL".into()),
                None => host,
            };
            expect_host(host)?;
            path
        } else if let Some((first, rest)) = s.split_once('/') {
            if first.contains('.') {
                expect_host(first)?;
                rest
            } else {
                s
            }
        } else {
            return Err(format!("'{s}' is not owner/name or a GitHub URL"));
        };

        let path = path.trim_end_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path);
        let mut parts = path.split('/');
        let (owner, name) = match (parts.next(), parts.next(), parts.next()) {
            (Some(o), Some(n), None) => (o, n),
            _ => return Err(format!("'{s}' must name exactly one owner/name repository")),
        };
        if !valid_owner(owner) {
            return Err(format!("'{owner}' is not a valid GitHub owner"));
        }
        if !valid_name(name) {
            return Err(format!("'{name}' is not a valid GitHub repository name"));
        }
        Ok(RepoRef {
            owner: owner.to_string(),
            name: name.to_string(),
        })
    }

    pub fn canonical_key(&self) -> String {
        format!("{HOST}/{}/{}", self.owner, self.name).to_ascii_lowercase()
    }

    pub fn clone_url(&self, protocol: Protocol) -> String {
        match protocol {
            Protocol::Ssh => format!("git@{HOST}:{}/{}.git", self.owner, self.name),
            Protocol::Https => format!("https://{HOST}/{}/{}.git", self.owner, self.name),
        }
    }
}

/// The canonical key of a remote URL, or None when it is not a GitHub
/// repository this tool understands.
pub fn canonical_key_of_remote(url: &str) -> Option<String> {
    RepoRef::parse(url).ok().map(|r| r.canonical_key())
}

fn expect_host(host: &str) -> Result<(), String> {
    if host.eq_ignore_ascii_case(HOST) || host.eq_ignore_ascii_case("www.github.com") {
        Ok(())
    } else {
        Err(format!(
            "only {HOST} repositories are supported, not '{host}'"
        ))
    }
}

// GitHub: 1 to 39 alphanumerics or single hyphens, not at either end.
fn valid_owner(s: &str) -> bool {
    (1..=39).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}

// GitHub: alphanumerics, '.', '-' and '_', at most 100; '.' and '..' are not names.
fn valid_name(s: &str) -> bool {
    (1..=100).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        && s != "."
        && s != ".."
}
