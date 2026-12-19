use std::io::{self, Write};

use bmir_quaver::{QuaDocument, serialize_qua_document};

#[derive(Default)]
struct HostileWriter {
    attempts: usize,
}

impl Write for HostileWriter {
    fn write(&mut self, _buffer: &[u8]) -> io::Result<usize> {
        self.attempts += 1;
        Err(io::Error::other("intentional hostile-writer failure"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn public_serializer_streams_fields_and_propagates_writer_failures() {
    // No caller-side newline handling, string allocation, or `std::fmt`
    // formatter is involved. The caller retains ownership of the writer.
    let mut hostile = HostileWriter::default();
    let error = serialize_qua_document(&QuaDocument::default(), &mut hostile).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("intentional hostile-writer failure")
    );
    assert!(hostile.attempts > 0);
}
