use std::io;

use crate::api::client::ApiClient;

#[cfg(test)]
thread_local! {
    static TEST_CLIENT: std::cell::RefCell<Option<ApiClient>> = const { std::cell::RefCell::new(None) };
}

pub(super) fn is_remote() -> bool {
    false
}

pub(super) fn api_client() -> io::Result<ApiClient> {
    #[cfg(test)]
    if let Some(client) = TEST_CLIENT.with(|client| client.borrow().clone()) {
        return Ok(client);
    }
    Ok(ApiClient::local())
}

pub(super) fn server_status(
    client: &ApiClient,
) -> Result<crate::api::RuntimeStatus, crate::api::client::ApiClientError> {
    client.status()
}

pub(super) fn remote_error(error: io::Error) -> io::Error {
    error
}

pub(super) fn restart_guidance() -> String {
    crate::session::active_restart_after_update_guidance()
}

pub(super) fn remote_identity() -> Option<(String, String)> {
    None
}

pub(super) fn socket_label() -> String {
    crate::api::socket_path().display().to_string()
}

#[allow(dead_code)]
pub(super) fn remote_path_is_absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with('/')
        || path.starts_with("\\\\")
        || (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'/' | b'\\'))
}

pub(super) fn caller_pane_id() -> Option<String> {
    std::env::var("HERDR_PANE_ID")
        .ok()
        .filter(|value| !value.trim().is_empty())
}

#[cfg(test)]
pub(super) fn with_test_client<T>(client: ApiClient, run: impl FnOnce() -> T) -> T {
    struct TestClientScope(Option<ApiClient>);
    impl Drop for TestClientScope {
        fn drop(&mut self) {
            TEST_CLIENT.with(|slot| *slot.borrow_mut() = self.0.take());
        }
    }
    let _scope = TEST_CLIENT.with(|slot| TestClientScope(slot.replace(Some(client))));
    run()
}
