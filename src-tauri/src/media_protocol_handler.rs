use crate::application::media_protocol::{MediaProtocolService, MediaResponse};
use std::sync::{Arc, Mutex};

pub(crate) fn handle_media_protocol_request(
    slot: Arc<Mutex<Option<Arc<MediaProtocolService>>>>,
    request: tauri::http::Request<Vec<u8>>,
    responder: tauri::UriSchemeResponder,
) {
    tauri::async_runtime::spawn(async move {
        let path = request.uri().path().to_owned();
        let response = if !matches!(path.as_str(), "/video" | "/audio") {
            MediaResponse {
                status: 404,
                headers: Default::default(),
                body: Vec::new(),
            }
        } else {
            let project_id = query_param(request.uri().query(), "projectId");
            let asset_id = query_param(request.uri().query(), "assetId");
            let method = request.method().as_str().to_owned();
            let range = request
                .headers()
                .get("range")
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            let Some(protocol) = slot.lock().ok().and_then(|value| value.clone()) else {
                responder.respond(
                    tauri::http::Response::builder()
                        .status(503)
                        .body(Vec::new())
                        .expect("protocol response builder should accept empty body"),
                );
                return;
            };
            match (project_id, asset_id) {
                (Some(project_id), Some(asset_id)) => {
                    protocol
                        .handle_path(
                            Some(path.as_str()),
                            &method,
                            &project_id,
                            &asset_id,
                            range.as_deref(),
                        )
                        .await
                }
                _ => MediaResponse {
                    status: 404,
                    headers: Default::default(),
                    body: Vec::new(),
                },
            }
        };
        let mut builder = tauri::http::Response::builder().status(response.status);
        for (name, value) in response.headers {
            builder = builder.header(name, value);
        }
        responder.respond(
            builder
                .body(response.body)
                .expect("protocol response builder should accept media body"),
        );
    });
}

fn query_param(query: Option<&str>, key: &str) -> Option<String> {
    query?
        .split('&')
        .filter_map(|part| part.split_once('='))
        .find(|(candidate, _)| *candidate == key)
        .and_then(|(_, value)| percent_decode(value))
}

fn percent_decode(value: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(value.len());
    let mut chars = value.as_bytes().iter().copied();
    while let Some(byte) = chars.next() {
        match byte {
            b'+' => bytes.push(b' '),
            b'%' => {
                let high = chars.next().and_then(hex_value)?;
                let low = chars.next().and_then(hex_value)?;
                bytes.push((high << 4) | low);
            }
            other => bytes.push(other),
        }
    }
    String::from_utf8(bytes).ok()
}

fn hex_value(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}
