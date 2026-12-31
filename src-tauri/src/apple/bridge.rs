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

fn reply<T: Serialize>(op: impl FnOnce() -> Result<T> + std::panic::UnwindSafe) -> *mut c_char {
    let result = catch_unwind(|| {
        #[cfg(target_os = "macos")]
        let op = || {
            ensure!(
                objc2::MainThreadMarker::new().is_none(),
                "Run editor operations off the main thread."
            );
            op()
        };
        let response = match op() {
            Ok(value) => Reply::Result(value),
            Err(err) => Reply::Error(format!("{err:#}")),
        };
        // Serialize large imports directly, without an intermediate JSON value tree.
        let bytes = serde_json::to_vec(&response).ok()?;
        CString::new(bytes).ok().map(CString::into_raw)
    });
    match result {
        Ok(Some(ptr)) => return ptr,
        Ok(None) => (),
        Err(payload) => {
            // A custom panic payload can itself panic on drop across the C boundary.
            if !payload.is::<String>() && !payload.is::<&str>() {
                std::mem::forget(payload);
            }
        }
    }
    c"{\"error\":\"Internal editor failure.\"}"
        .to_owned()
        .into_raw()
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
    reply(|| {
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
    reply(|| {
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
