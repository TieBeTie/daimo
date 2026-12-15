//! Every download of Daimo and its setup goes through [`get`]. The releases are in a private GitHub repository: a
//! tester who is a collaborator keeps a token that can only read (Credential Manager of Windows, target
//! [`TOKEN`], written once with `cmdkey /generic:Daimo/github /user:github /pass:<token>`). With it, a call to the
//! API carries the token, and a file of a release is fetched as an asset of the API, which a private repository
//! needs. The token goes to api.github.com only: never to another host, nor along a redirect (ureq strips it).

/// Where the token is kept in the Credential Manager.
pub const TOKEN: &str = "Daimo/github";

/// A request ready to send: its URL and its headers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
}

/// The request for `url` with `token`. A file of a release (github.com/<owner>/<repo>/releases/download/<tag>/<name>)
/// becomes its asset of the API, its id asked of `asset_id(api_url_of_the_release, name)`.
pub fn ask(url: &str, token: Option<&str>, asset_id: &dyn Fn(&str, &str) -> Result<u64, String>) -> Result<Ask, String> {
    let plain = Ask { url: url.into(), headers: Vec::new() };
    let Some(token) = token else { return Ok(plain) };
    let bearer = ("Authorization", format!("Bearer {token}"));
    if url.starts_with(API) {
        return Ok(Ask { url: url.into(), headers: vec![bearer] });
    }
    // github.com/<owner>/<repo>/releases/download/<tag>/<name>, or /releases/latest/download/<name>
    let Some(rest) = url.strip_prefix("https://github.com/") else { return Ok(plain) };
    let parts: Vec<&str> = rest.split('/').collect();
    let (owner, repo, release, name) = match parts[..] {
        [owner, repo, "releases", "download", tag, name] => (owner, repo, format!("tags/{tag}"), name),
        [owner, repo, "releases", "latest", "download", name] => (owner, repo, "latest".to_string(), name),
        _ => return Ok(plain),
    };
    let repo = format!("{API}repos/{owner}/{repo}/releases");
    let id = asset_id(&format!("{repo}/{release}"), name)?;
    Ok(Ask { url: format!("{repo}/assets/{id}"), headers: vec![bearer, ("Accept", "application/octet-stream".into())] })
}

/// The request for `url` as it goes out: with the token of the Credential Manager when there is one.
pub fn get(url: &str) -> Result<ureq::RequestBuilder<ureq::typestate::WithoutBody>, String> {
    get_by(&ureq::Agent::new_with_defaults(), url)
}

/// The same through `agent` (its time limit).
pub fn get_by(agent: &ureq::Agent, url: &str) -> Result<ureq::RequestBuilder<ureq::typestate::WithoutBody>, String> {
    let token = crate::cred::read(TOKEN);
    let a = ask(url, token.as_deref(), &|release, name| asset_of(agent, release, name, token.as_deref()))?;
    Ok(a.headers.into_iter().fold(agent.get(&a.url), |r, (k, v)| r.header(k, v)))
}

#[derive(serde::Deserialize)]
struct Release {
    assets: Vec<Asset>,
}

#[derive(serde::Deserialize)]
struct Asset {
    id: u64,
    name: String,
}

/// The id of the asset `name` of the release at `release` (a URL of the API).
fn asset_of(agent: &ureq::Agent, release: &str, name: &str, token: Option<&str>) -> Result<u64, String> {
    let mut r = agent.get(release).header("Accept", "application/vnd.github+json");
    if let Some(t) = token {
        r = r.header("Authorization", format!("Bearer {t}"));
    }
    let body = r.call().map_err(|e| format!("{release}: {e}"))?.into_body().read_to_string().map_err(|e| e.to_string())?;
    let release_of: Release = serde_json::from_str(&body).map_err(|e| format!("{release}: {e}"))?;
    release_of.assets.into_iter().find(|a| a.name == name).map(|a| a.id).ok_or_else(|| format!("{release}: no asset {name}"))
}

/// The API of GitHub, the one host the token goes to.
const API: &str = "https://api.github.com/";

#[cfg(test)]
mod tests {
    use super::*;

    fn no_asset(_: &str, _: &str) -> Result<u64, String> {
        panic!("no release is looked up")
    }

    #[test]
    fn without_a_token_nothing_changes() {
        for url in ["https://api.github.com/repos/o/r/releases", "https://github.com/o/r/releases/download/v1/a.zip", "https://huggingface.co/x/resolve/main/m.onnx"] {
            assert_eq!(ask(url, None, &no_asset), Ok(Ask { url: url.into(), headers: Vec::new() }), "{url}");
        }
    }

    #[test]
    fn the_token_goes_to_the_api_of_github_only() {
        let api = ask("https://api.github.com/repos/o/r/releases/latest", Some("t0k"), &no_asset).unwrap();
        assert_eq!(api.headers, [("Authorization", "Bearer t0k".to_string())]);
        for url in ["https://huggingface.co/x/resolve/main/m.onnx", "https://evil.example/api.github.com/x", "https://api.github.com.evil.example/x", "http://api.github.com/x"] {
            assert_eq!(ask(url, Some("t0k"), &no_asset).unwrap().headers, Vec::new(), "{url}: the token stays home");
        }
    }

    #[test]
    fn a_file_of_a_release_is_fetched_as_its_asset() {
        let asked = std::sync::Mutex::new(Vec::new());
        let id = |release: &str, name: &str| {
            asked.lock().unwrap().push((release.to_string(), name.to_string()));
            Ok(42)
        };
        let a = ask("https://github.com/TieBeTie/daimo/releases/download/v0.1.44/daimo-x86-64-v3.zip", Some("t0k"), &id).unwrap();
        assert_eq!(a.url, "https://api.github.com/repos/TieBeTie/daimo/releases/assets/42");
        assert_eq!(a.headers, [("Authorization", "Bearer t0k".to_string()), ("Accept", "application/octet-stream".to_string())]);
        assert_eq!(*asked.lock().unwrap(), [("https://api.github.com/repos/TieBeTie/daimo/releases/tags/v0.1.44".to_string(), "daimo-x86-64-v3.zip".to_string())]);
        let latest = ask("https://github.com/o/r/releases/latest/download/daimo-x.zip", Some("t0k"), &id).unwrap();
        assert_eq!(latest.url, "https://api.github.com/repos/o/r/releases/assets/42");
        assert_eq!(asked.lock().unwrap()[1], ("https://api.github.com/repos/o/r/releases/latest".to_string(), "daimo-x.zip".to_string()), "the setup takes the newest release");
        let missing = |_: &str, name: &str| Err(format!("no asset {name}"));
        assert!(ask("https://github.com/o/r/releases/download/v1/a.zip", Some("t"), &missing).unwrap_err().contains("no asset a.zip"));
    }
}
