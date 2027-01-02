//! Bounded synchronous C interface. Calls are made off the main thread. The native
//! app and Rust are one trust domain. Validate messages, never dereference a path
//! or an object address supplied via JSON, and release results on the Rust heap.
use super::{frame, library, request::Request, Editor, WindowTarget};
use anyhow::{ensure, Context, Result};
use serde::{de, Deserialize, Serialize};
use std::{
    ffi::{c_char, c_void, CString},
    panic::catch_unwind,
    sync::OnceLock,
    time::Instant,
};
use tokio::sync::Semaphore;

static EDITOR: OnceLock<Editor> = OnceLock::new();
static STARTING: Semaphore = Semaphore::const_new(1);
static IMPORTING: Semaphore = Semaphore::const_new(1);
// Match Engine's operation queue even when called directly through the C API.
static THUMBNAILS: Semaphore = Semaphore::const_new(4);
const MESSAGE_LIMIT: usize = 32 * 1024;
const IMPORT_LIMIT: usize = 4 * 1024 * 1024;

fn editor() -> Result<&'static Editor> {
    EDITOR.get().context("The renderer is still starting.")
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Reply<T> {
    Result(T),
    Error(String),
}

// Keep these discriminants and the return layout in sync with macos/Extents.h.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Ok = 0,
    Failed = 1,
    Invalid = 2,
    Io = 3,
    Sidecar = 4,
    Internal = 5,
}

impl Outcome {
    // Classify by type only. Messages and source chains can contain paths.
    fn failure(error: &anyhow::Error) -> Self {
        if error.is::<crate::core::sidecar::SidecarError>() {
            Self::Sidecar
        } else if error.is::<serde_json::Error>() {
            Self::Invalid
        } else if error.is::<std::io::Error>() {
            Self::Io
        } else {
            Self::Failed
        }
    }
}

#[repr(C)]
struct TimedReply {
    reply: *mut c_char,
    sequence: u64,
    elapsed_ns: u64,
    outcome: Outcome,
}

fn reply<T: Serialize>(op: impl FnOnce() -> Result<T> + std::panic::UnwindSafe) -> *mut c_char {
    timed_reply(0, op).reply
}

fn timed_reply<T: Serialize>(
    sequence: u64,
    op: impl FnOnce() -> Result<T> + std::panic::UnwindSafe,
) -> TimedReply {
    // Zero is the ordinary path, including every frame and slider update.
    let start = (sequence != 0).then(Instant::now);
    let result = catch_unwind(|| {
        #[cfg(target_os = "macos")]
        let op = || {
            ensure!(
                objc2::MainThreadMarker::new().is_none(),
                "Run editor operations off the main thread."
            );
            op()
        };
        let (response, outcome) = match op() {
            Ok(value) => (Reply::Result(value), Outcome::Ok),
            Err(err) => {
                let code = if sequence == 0 {
                    Outcome::Failed
                } else {
                    Outcome::failure(&err)
                };
                (Reply::Error(format!("{err:#}")), code)
            }
        };
        // Serialize large imports directly, without an intermediate JSON value tree.
        let bytes = serde_json::to_vec(&response).ok()?;
        Some((CString::new(bytes).ok()?, outcome))
    });
    let (response, outcome) = match result {
        Ok(pair) => pair,
        Err(payload) => {
            // A custom panic payload can itself panic on drop across the C boundary.
            if !payload.is::<String>() && !payload.is::<&str>() {
                std::mem::forget(payload);
            }
            None
        }
    }
    .unwrap_or_else(|| {
        (
            c"{\"error\":\"Internal editor failure.\"}".to_owned(),
            Outcome::Internal,
        )
    });
    TimedReply {
        reply: response.into_raw(),
        sequence,
        elapsed_ns: start.map_or(0, |at| at.elapsed().as_nanos() as u64),
        outcome,
    }
}

// A 4 MiB array can hold over a million empty strings. Stop allocating at
// the selection limit, before validating paths or touching the filesystem.
struct ImportPaths(Vec<String>);

impl<'de> Deserialize<'de> for ImportPaths {
    fn deserialize<D: de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Paths;
        impl<'a> de::Visitor<'a> for Paths {
            type Value = ImportPaths;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an array of local paths")
            }

            fn visit_seq<A: de::SeqAccess<'a>>(self, mut seq: A) -> Result<ImportPaths, A::Error> {
                let mut paths = Vec::new();
                while let Some(path) = seq.next_element()? {
                    if paths.len() == library::MAX_SELECTION {
                        return Err(de::Error::custom("Too many paths."));
                    }
                    paths.push(path);
                }
                Ok(ImportPaths(paths))
            }
        }
        deserializer.deserialize_seq(Paths)
    }
}

/// # Safety
/// For accepted lengths, bytes must be readable and immutable through deserialization.
unsafe fn parse<T: serde::de::DeserializeOwned>(
    bytes: *const u8,
    len: usize,
    limit: usize,
) -> Result<T> {
    ensure!(
        !bytes.is_null() && (1..=limit).contains(&len),
        "Invalid message buffer."
    );
    // SAFETY: bounded above by the fixed protocol limits and borrowed only here.
    Ok(serde_json::from_slice(unsafe {
        std::slice::from_raw_parts(bytes, len)
    })?)
}

/// # Safety
/// Any non-null pointer must refer to a CAMetalLayer kept alive for the process
/// after successful startup. No Swift view may replace it.
#[no_mangle]
unsafe extern "C" fn extents_start(layer: *mut c_void, width: u32, height: u32) -> *mut c_char {
    reply(|| {
        frame(width, height)?;
        let _starting = STARTING
            .try_acquire()
            .context("Stage initialization unavailable.")?;
        ensure!(
            !layer.is_null() && EDITOR.get().is_none(),
            "Invalid or duplicate stage."
        );
        let editor = Editor::new(WindowTarget {
            layer,
            width,
            height,
        })?;
        ensure!(
            EDITOR.set(editor).is_ok(),
            "Another renderer is already active."
        );
        Ok(true)
    })
}

/// # Safety
/// For non-null, in-range input the host lends an immutable readable buffer
/// of length len for the duration of the call.
#[no_mangle]
unsafe extern "C" fn extents_request(bytes: *const u8, len: usize) -> *mut c_char {
    // SAFETY: identical input lifetime, with timing disabled.
    unsafe { extents_timed_request(bytes, len, 0).reply }
}

/// # Safety
/// Same input lifetime and reply ownership as extents_request.
#[no_mangle]
unsafe extern "C" fn extents_timed_request(
    bytes: *const u8,
    len: usize,
    sequence: u64,
) -> TimedReply {
    timed_reply(sequence, || {
        // SAFETY: the host lends immutable Data.withUnsafeBytes only for this call.
        let command: Request = unsafe { parse(bytes, len, MESSAGE_LIMIT) }?;
        let state = editor()?;
        match command {
            Request::Thumbnail { id } | Request::Metadata { id } => {
                let _permit = THUMBNAILS
                    .try_acquire()
                    .context("Too many image requests.")?;
                let result = state.execute(command)?;
                // A replaced or reimported file must not inherit a late result.
                state.path(id)?;
                Ok(result)
            }
            _ => state.execute(command),
        }
    })
}

/// # Safety
/// Same buffer lifetime as extents_request. Called only for local user selections.
#[no_mangle]
unsafe extern "C" fn extents_import(bytes: *const u8, len: usize, recursive: bool) -> *mut c_char {
    // SAFETY: identical input lifetime, with timing disabled.
    unsafe { extents_timed_import(bytes, len, recursive, 0).reply }
}

/// # Safety
/// Same input lifetime and reply ownership as extents_import.
#[no_mangle]
unsafe extern "C" fn extents_timed_import(
    bytes: *const u8,
    len: usize,
    recursive: bool,
    sequence: u64,
) -> TimedReply {
    timed_reply(sequence, || {
        let _importing = IMPORTING
            .try_acquire()
            .context("Another import is running.")?;
        // SAFETY: the host lends this buffer only for the duration of this call.
        let ImportPaths(paths) = unsafe { parse(bytes, len, IMPORT_LIMIT) }?;
        let state = editor()?;
        library::import(&state.library, &state.db, paths, recursive)
    })
}

/// # Safety
/// Consumes one unmodified non-null result exactly once, after Swift has copied it.
#[no_mangle]
unsafe extern "C" fn extents_release(ptr: *mut c_char) {
    if !ptr.is_null() {
        // SAFETY: the caller has exclusive ownership of the pointer returned by reply.
        drop(unsafe { CString::from_raw(ptr) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::{ffi::CStr, ptr};

    fn request(bytes: &[u8]) -> Result<Request> {
        // SAFETY: the borrowed slice lives through parse.
        unsafe { parse(bytes.as_ptr(), bytes.len(), MESSAGE_LIMIT) }
    }

    unsafe fn consume(reply: *mut c_char) -> Value {
        assert!(!reply.is_null());
        // SAFETY: the caller transfers an owned reply. Copy before releasing it.
        let copy = unsafe { CStr::from_ptr(reply) }.to_bytes().to_vec();
        unsafe { extents_release(reply) };
        serde_json::from_slice(&copy).unwrap()
    }

    #[test]
    fn replies_survive_release_and_contain_panics() {
        // SAFETY: consume takes each fresh reply exactly once.
        unsafe {
            assert_eq!(consume(reply(|| Ok("é\0🌅"))), json!({"result":"é\0🌅"}));
            assert_eq!(
                consume(reply::<()>(|| anyhow::bail!("bad\ninput"))),
                json!({"error":"bad\ninput"})
            );
            assert_eq!(
                consume(reply::<()>(|| panic!("test panic"))),
                json!({"error":"Internal editor failure."})
            );
            assert_eq!(consume(reply(|| Ok(true))), json!({"result":true}));
        }
    }

    #[test]
    fn timing_carries_only_scalar_codes_alongside_an_unchanged_reply() {
        let plain = timed_reply(0, || Ok(true));
        assert_eq!((plain.sequence, plain.elapsed_ns), (0, 0));
        let measured = timed_reply(42, || Ok(true));
        assert_eq!(measured.sequence, 42);
        assert_eq!(measured.outcome, Outcome::Ok);
        // SAFETY: each pointer is a fresh, owned reply released exactly once.
        unsafe {
            assert_eq!(consume(plain.reply), consume(measured.reply));
        }

        let invalid = br#"{"op":"preview","path":"private-canary.png"}"#;
        // SAFETY: the immutable fixture outlives both synchronous calls.
        unsafe {
            let first = extents_request(invalid.as_ptr(), invalid.len());
            let next = extents_timed_request(invalid.as_ptr(), invalid.len(), 43);
            assert_eq!(next.sequence, 43);
            assert_eq!(next.outcome, Outcome::Invalid);
            assert_eq!(consume(first), consume(next.reply));
        }
    }

    #[test]
    fn timing_classifies_typed_failures_and_panics_without_formatting_them_as_codes() {
        use crate::core::sidecar::SidecarError;
        let failures = [
            (
                anyhow::anyhow!("synthetic-sensitive-message"),
                Outcome::Failed,
            ),
            (
                anyhow::Error::new(std::io::Error::other("private")).context("private"),
                Outcome::Io,
            ),
            (
                anyhow::Error::new(SidecarError::WriteFailed {
                    path: "synthetic-private.exts".into(),
                    source: std::io::Error::other("private"),
                }),
                Outcome::Sidecar,
            ),
        ];
        for (error, expected) in failures {
            let measured = timed_reply::<()>(7, || Err(error));
            assert_eq!(measured.outcome, expected);
            // SAFETY: consume the sole owned reply.
            assert!(unsafe { consume(measured.reply) }["error"].is_string());
        }
        let caught = timed_reply::<()>(9, || panic!("synthetic failure"));
        assert_eq!(caught.outcome, Outcome::Internal);
        // SAFETY: the fallback also produces a fresh reply.
        assert_eq!(
            unsafe { consume(caught.reply) }["error"],
            "Internal editor failure."
        );
    }

    #[test]
    fn invalid_arguments_fail_before_start_or_access() {
        let bytes = [0xffu8];
        let paths = serde_json::to_vec(&vec![""; library::MAX_SELECTION + 1]).unwrap();
        assert!(paths.len() < IMPORT_LIMIT);
        assert!(serde_json::from_slice::<ImportPaths>(&paths).is_err());
        assert_eq!(
            serde_json::from_slice::<ImportPaths>(br#"["/frame.jpg"]"#)
                .unwrap()
                .0,
            ["/frame.jpg"]
        );
        // SAFETY: invalid lengths and nulls are rejected before dereferencing.
        unsafe {
            for ptr in [
                extents_start(ptr::null_mut(), 1, 1),
                extents_request(ptr::null(), 1),
                extents_request(bytes.as_ptr(), 0),
                extents_request(bytes.as_ptr(), usize::MAX),
                extents_request(bytes.as_ptr(), 1),
                extents_import(ptr::null(), 1, false),
                extents_import(bytes.as_ptr(), IMPORT_LIMIT + 1, false),
            ] {
                assert!(consume(ptr)["error"].is_string());
            }
        }
    }

    #[test]
    fn no_file_authority_or_unknown_fields_in_editor_messages() {
        for bad in [
            r#"{"op":"open","path":"../other.png"}"#,
            r#"{"op":"save","token":1,"serial":4,"path":"other.exts"}"#,
            r#"{"op":"save","token":1,"serial":4,"serial":8}"#,
            r#"{"op":"select","id":-1,"width":700,"height":500}"#,
            r#"{"op":"eval","script":"x"}"#,
            r#"{"op":"edit","token":9,"serial":1,"recipe":{"gain":1}}"#,
        ] {
            assert!(request(bad.as_bytes()).is_err(), "{bad}");
        }
        assert!(request(br#"{"op":"save","token":1,"serial":2}"#).is_ok());
        assert!(request(&[0; MESSAGE_LIMIT + 1]).is_err());
    }
}
