use num_complex::Complex32;
use std::path::PathBuf;

use std::io::Read;
use std::io::{self, Seek};

use std::io::BufReader;

pub struct FileSource {
    reader: BufReader<std::fs::File>,
}

impl FileSource {
    pub fn new(path: PathBuf) -> Result<Self, std::io::Error> {
        let file = std::fs::File::open(path)?;
        let reader = BufReader::new(file);
        Ok(Self { reader })
    }

    pub fn reset(&mut self) -> Result<(), std::io::Error> {
        self.reader.rewind()?;
        Ok(())
    }
}

impl Iterator for FileSource {
    type Item = Complex32;

    fn next(&mut self) -> Option<Self::Item> {
        // Read std::mem::size_of::<Complex32>() bytes from the file
        let mut buffer = [0u8; std::mem::size_of::<Complex32>()];

        match self.reader.read_exact(&mut buffer) {
            Ok(_) => {
                let re = f32::from_ne_bytes([buffer[0], buffer[1], buffer[2], buffer[3]]);
                let im = f32::from_ne_bytes([buffer[4], buffer[5], buffer[6], buffer[7]]);
                let complex = Complex32::new(re, im);

                Some(complex)
            }
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                // EOF reached, reset and continue reading from the start
                self.reset().ok();
                self.next() // Recursively try to read again from the start
            }
            Err(_) => None, // Any other error
        }
    }
}
