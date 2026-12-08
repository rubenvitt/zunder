//! Links to the web UI that open the app (universal links on iOS): the
//! web UI routes by fragment (`https://<server>/#/aufgabe/ZUN-42`), so a
//! link to the server's start page carries the view to show.

use url::Url;

/// The web UI route (`#/aufgabe/ZUN-42`, `#/` for the start page) of a
/// link to the server's start page; `None` for every other URL (the login
/// callback, other paths of the server, other schemes).
pub fn route(url: &Url) -> Option<String> {
    if url.scheme() != "https" || url.host_str().is_none() || !matches!(url.path(), "" | "/") {
        return None;
    }
    match url.fragment() {
        Some(fragment) if fragment.starts_with('/') => Some(format!("#{fragment}")),
        _ => Some("#/".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route_of(url: &str) -> Option<String> {
        route(&Url::parse(url).unwrap())
    }

    #[test]
    fn takes_the_route_from_the_fragment() {
        assert_eq!(
            route_of("https://zunder.example.org/#/aufgabe/ZUN-42").as_deref(),
            Some("#/aufgabe/ZUN-42")
        );
        assert_eq!(
            route_of("https://zunder.example.org/#/bereiche/project/p1").as_deref(),
            Some("#/bereiche/project/p1")
        );
        assert_eq!(
            route_of("https://zunder.example.org/?x=1#/inbox").as_deref(),
            Some("#/inbox")
        );
    }

    #[test]
    fn start_page_without_route() {
        assert_eq!(
            route_of("https://zunder.example.org").as_deref(),
            Some("#/")
        );
        assert_eq!(
            route_of("https://zunder.example.org/").as_deref(),
            Some("#/")
        );
        assert_eq!(
            route_of("https://zunder.example.org/#top").as_deref(),
            Some("#/")
        );
    }

    #[test]
    fn ignores_other_urls() {
        assert_eq!(route_of("dev.rubeen.zunder:/oauth?code=x&state=y"), None);
        assert_eq!(route_of("http://zunder.example.org/#/inbox"), None);
        assert_eq!(route_of("https://zunder.example.org/oauth/authorize"), None);
        assert_eq!(
            route_of("https://zunder.example.org/calendar/zc_x.ics"),
            None
        );
    }
}
