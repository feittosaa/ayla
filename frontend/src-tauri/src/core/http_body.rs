//! Limites aplicados aos bytes recebidos, inclusive em respostas comprimidas ou sem tamanho.
use reqwest::Response;

pub(super) async fn prefix(mut response: Response, limit: usize) -> Result<Vec<u8>, reqwest::Error> {
    let mut bytes = Vec::new();
    while bytes.len() < limit {
        let Some(chunk) = response.chunk().await? else { break };
        let take = chunk.len().min(limit - bytes.len());
        bytes.extend_from_slice(&chunk[..take]);
    }
    Ok(bytes)
}

pub(super) async fn complete(response: Response, limit: usize, oversize: &str, interrupted: &str) -> Result<Vec<u8>, String> {
    if response.content_length().is_some_and(|size| size > limit as u64) {
        return Err(oversize.into());
    }
    let bytes = prefix(response, limit.saturating_add(1)).await.map_err(|_| interrupted)?;
    if bytes.len() > limit { Err(oversize.into()) } else { Ok(bytes) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunks() -> Response {
        let chunks = futures_util::stream::iter([Ok::<_, std::io::Error>("abc"), Ok("def")]);
        tauri::http::Response::new(reqwest::Body::wrap_stream(chunks)).into()
    }

    #[tokio::test]
    async fn limit_applies_between_chunks_without_content_length() {
        assert_eq!(prefix(chunks(), 4).await.unwrap(), b"abcd");
        assert_eq!(complete(chunks(), 6, "size", "io").await.unwrap(), b"abcdef");
        assert_eq!(complete(chunks(), 5, "size", "io").await.unwrap_err(), "size");
    }
}
