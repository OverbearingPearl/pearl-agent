//! route --- which endpoint the request in flight is sent to.
//!
//! A row normally asks the endpoint its line's chosen candidate names. A
//! oneshot row may name a model of its own, and a model is an endpoint and an
//! id together: the id goes to the server its candidate named, not to the
//! bar's. The runner knows the row's endpoint; the client was built once at
//! launch and asks this module at the moment of the request. A task that
//! scoped no endpoint reads `None` and the caller falls back to the bar.

tokio::task_local! {
    static ENDPOINT: Option<String>;
}

/// Run `future` with `endpoint` as the request in flight's destination.
/// `None`, or an empty string, means "the bar's choice".
pub async fn with_endpoint<F: std::future::Future>(
    endpoint: Option<String>,
    future: F,
) -> F::Output {
    let endpoint = endpoint.filter(|e| !e.trim().is_empty());
    ENDPOINT.scope(endpoint, future).await
}

/// The endpoint the current task overrode, when it did.
pub fn current_endpoint() -> Option<String> {
    ENDPOINT
        .try_with(|endpoint| endpoint.clone())
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_task_without_a_scope_reads_none() {
        assert_eq!(current_endpoint(), None);
    }

    #[tokio::test]
    async fn a_scoped_task_reads_its_endpoint_and_a_sibling_does_not() {
        let scoped = tokio::spawn(with_endpoint(
            Some(String::from("https://example.test/v1")),
            async { current_endpoint() },
        ));
        let plain = tokio::spawn(async { current_endpoint() });
        assert_eq!(
            scoped.await.unwrap().as_deref(),
            Some("https://example.test/v1")
        );
        assert_eq!(plain.await.unwrap(), None);
    }

    #[tokio::test]
    async fn an_empty_endpoint_scopes_as_none() {
        let got = with_endpoint(Some(String::new()), async { current_endpoint() }).await;
        assert_eq!(got, None);
    }
}
