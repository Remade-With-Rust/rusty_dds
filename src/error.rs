// The MIT License (MIT)
//
// Copyright (c) 2018 Michael Dilger
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in
// all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
// THE SOFTWARE.

use std::fmt;

/// What can go wrong when reading, decoding, encoding or planning an upload.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// Reading or writing failed.
    Io(std::io::Error),
    /// The data does not start with the magic number of the format.
    BadMagicNumber,
    /// A header field or an argument has an impossible value; the text names it.
    InvalidField(String),
    /// The data ends before the header does.
    ShortFile,
    /// This operation does not exist for this format.
    UnsupportedFormat,
    /// The mip level, layer, face or size does not exist, or is larger than this
    /// machine can address.
    OutOfBounds,
    /// Payload is shorter than the layout implied by the headers.
    TruncatedData,
    /// A caller-supplied byte budget was exceeded while reading
    /// (see [`crate::Dds::read_limited`]). `at_least` is a lower bound: the
    /// read stops at the budget rather than measuring the whole stream.
    SizeLimitExceeded {
        /// The limit the caller gave, in bytes.
        limit: usize,
        /// Bytes seen before reading stopped.
        at_least: usize,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match *self {
            Error::Io(ref e) => write!(f, "{}", e),
            Error::BadMagicNumber => write!(f, "Bad Magic Number"),
            Error::InvalidField(ref s) => write!(f, "Invalid Field: {}", s),
            Error::ShortFile => write!(f, "File is cut short"),
            Error::UnsupportedFormat => {
                write!(f, "Format is not supported well enough for this operation")
            }
            Error::OutOfBounds => write!(f, "Request is out of bounds"),
            Error::TruncatedData => {
                write!(f, "Payload is truncated relative to header layout")
            }
            Error::SizeLimitExceeded { limit, at_least } => write!(
                f,
                "Payload exceeds the {limit}-byte read limit (at least {at_least} bytes)"
            ),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match *self {
            Error::Io(ref e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::Io(e)
    }
}
