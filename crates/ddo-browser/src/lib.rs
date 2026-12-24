#![forbid(unsafe_code)]

use anyhow::{ensure, Context, Result};
use axum::body::Body;
use axum::http::{header, request};
use axum::Router;
use brotli_decompressor::Decompressor;
use ddo_api::{browser_app, AppState};
use http_body_util::BodyExt;
use rusqlite::{Connection, MAIN_DB};
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::io::Read;
use std::pin::pin;
use std::task::{Poll, Waker};
use tower::ServiceExt;

const COMPRESSED_BYTES_PER_READ: usize = 64 * 1024;

#[derive(Default)]
pub struct BrowserSession {
    incoming_bytes: Vec<u8>,
    outgoing_bytes: Vec<u8>,
    api: Option<Router>,
}

#[derive(Deserialize)]
struct PairFacts {
    api_commit: String,
    built_at: String,
    unpacked_bytes: usize,
}

#[derive(Serialize)]
struct AnswerHead {
    status: u16,
    location: Option<String>,
}

impl BrowserSession {
    pub fn incoming_buffer(&mut self, byte_count: usize) -> &mut [u8] {
        self.incoming_bytes = vec![0; byte_count];
        &mut self.incoming_bytes
    }

    pub fn outgoing_bytes(&self) -> &[u8] {
        &self.outgoing_bytes
    }

    pub fn open_database(&mut self) -> bool {
        self.api = None;
        let facts_and_database = std::mem::take(&mut self.incoming_bytes);
        let opened = opened_api(&facts_and_database).map(|api| self.api = Some(api));
        self.leave_outgoing(opened.map(|()| Vec::new()))
    }

    pub fn answer_request(&mut self) -> bool {
        let path_and_query = std::mem::take(&mut self.incoming_bytes);
        let answer = self.api.clone().context("no database is open").and_then(|api| head_and_body(api, path_and_query));
        self.leave_outgoing(answer)
    }

    fn leave_outgoing(&mut self, outcome: Result<Vec<u8>>) -> bool {
        let has_succeeded = outcome.is_ok();
        self.outgoing_bytes = outcome.unwrap_or_else(|error| format!("{error:#}").into_bytes());
        has_succeeded
    }
}

fn opened_api(facts_and_database: &[u8]) -> Result<Router> {
    let line_end =
        facts_and_database.iter().position(|byte| *byte == b'\n').context("no line of facts to open with")?;
    let facts: PairFacts =
        serde_json::from_slice(&facts_and_database[..line_end]).context("reading the facts to open with")?;
    let db = unpacked_database(&facts_and_database[line_end + 1..], facts.unpacked_bytes)?;
    Ok(browser_app(AppState::for_browser(db, &facts.api_commit, &facts.built_at)?))
}

fn unpacked_database(compressed_database: &[u8], unpacked_byte_count: usize) -> Result<Connection> {
    let mut db = Connection::open_in_memory()?;
    let mut unpacking = Decompressor::new(compressed_database, COMPRESSED_BYTES_PER_READ);
    db.deserialize_read_exact(MAIN_DB, &mut unpacking, unpacked_byte_count, true)
        .with_context(|| format!("unpacking the database to {unpacked_byte_count} bytes"))?;
    ensure!(is_at_its_end(&mut unpacking), "the database does not end after {unpacked_byte_count} unpacked bytes");
    Ok(db)
}

fn is_at_its_end(unpacking: &mut Decompressor<&[u8]>) -> bool {
    let unpacks_nothing_more = matches!(unpacking.read(&mut [0]), Ok(0));
    let has_read_its_whole_buffer = matches!(unpacking.read(&mut [0]), Ok(0));
    unpacks_nothing_more && has_read_its_whole_buffer && unpacking.get_ref().is_empty()
}

fn head_and_body(api: Router, path_and_query: Vec<u8>) -> Result<Vec<u8>> {
    let request = request::Builder::new().uri(path_and_query).body(Body::empty())?;
    completed_without_waiting(async move {
        let response = api.oneshot(request).await?;
        let location = response.headers().get(header::LOCATION).map(|location| location.to_str()).transpose()?;
        let head = AnswerHead { status: response.status().as_u16(), location: location.map(str::to_string) };
        let mut outgoing_bytes = serde_json::to_vec(&head)?;
        outgoing_bytes.push(b'\n');
        outgoing_bytes.extend_from_slice(&response.into_body().collect().await?.to_bytes());
        Ok(outgoing_bytes)
    })
    .context("the API waited for something a browser cannot give it")?
}

fn completed_without_waiting<T>(work: impl Future<Output = T>) -> Option<T> {
    match pin!(work).poll(&mut std::task::Context::from_waker(Waker::noop())) {
        Poll::Ready(outcome) => Some(outcome),
        Poll::Pending => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_is_at_its_end_only_when_no_byte_follows_it_wherever_a_read_stops() {
        let mut stream = Vec::new();
        brotli::BrotliCompress(&mut b"a database".as_slice(), &mut stream, &Default::default()).unwrap();
        let followed_stream = [stream.as_slice(), b"7"].concat();
        for bytes_per_read in [1, stream.len(), stream.len() + 1, 4096] {
            for (compressed_bytes, expected) in [(&stream, true), (&followed_stream, false)] {
                let mut unpacking = Decompressor::new(compressed_bytes.as_slice(), bytes_per_read);
                unpacking.read_exact(&mut [0; b"a database".len()]).unwrap();
                assert_eq!(is_at_its_end(&mut unpacking), expected, "{bytes_per_read} bytes per read");
            }
        }
    }
}
