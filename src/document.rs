use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use encoding_rs::WINDOWS_1254;
use tempfile::NamedTempFile;

pub const MAX_FILE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Encoding {
    #[default]
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Windows1254,
}

impl Encoding {
    pub fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
            Self::Windows1254 => "Windows-1254",
        }
    }

    fn decode(self, bytes: &[u8]) -> io::Result<String> {
        let decoded = match self {
            Self::Utf8 | Self::Utf8Bom => std::str::from_utf8(bytes).ok().map(str::to_owned),
            Self::Utf16Le | Self::Utf16Be => {
                let (pairs, remainder) = bytes.as_chunks::<2>();
                if !remainder.is_empty() {
                    return Err(invalid("UTF-16 dosyası eksik bir baytla bitiyor."));
                }
                let units: Vec<_> = pairs
                    .iter()
                    .map(|&pair| match self {
                        Self::Utf16Le => u16::from_le_bytes(pair),
                        _ => u16::from_be_bytes(pair),
                    })
                    .collect();
                String::from_utf16(&units).ok()
            }
            Self::Windows1254 => WINDOWS_1254
                .decode_without_bom_handling_and_without_replacement(bytes)
                .map(|text| text.into_owned()),
        };
        let decoded = decoded.ok_or_else(|| {
            if self == Self::Utf8 {
                invalid("Dosya geçerli UTF-8 değil. Türkçe bir eski dosyaysa Dosya > Windows-1254 ile Aç seçeneğini kullanın.")
            } else {
                invalid("Dosya belirtilen metin kodlamasında okunamadı.")
            }
        })?;
        if decoded.contains('\0') {
            return Err(invalid(
                "Dosyada düz metin olarak düzenlenemeyen NUL karakteri var.",
            ));
        }
        Ok(decoded)
    }

    fn encode(self, text: &str) -> io::Result<Vec<u8>> {
        match self {
            Self::Utf8 => Ok(text.as_bytes().to_vec()),
            Self::Utf8Bom => Ok([&[0xef, 0xbb, 0xbf], text.as_bytes()].concat()),
            Self::Utf16Le | Self::Utf16Be => {
                let mut bytes = match self {
                    Self::Utf16Le => vec![0xff, 0xfe],
                    _ => vec![0xfe, 0xff],
                };
                for unit in text.encode_utf16() {
                    bytes.extend(match self {
                        Self::Utf16Le => unit.to_le_bytes(),
                        _ => unit.to_be_bytes(),
                    });
                }
                Ok(bytes)
            }
            Self::Windows1254 => {
                let (bytes, _, had_errors) = WINDOWS_1254.encode(text);
                if had_errors {
                    return Err(invalid(
                        "Metinde Windows-1254 ile yazılamayan karakterler var. Farklı Kaydet menüsünden UTF-8 olarak kaydedin.",
                    ));
                }
                Ok(bytes.into_owned())
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ending {
    CrLf,
    Lf,
    Cr,
}

impl Ending {
    fn as_str(self) -> &'static str {
        match self {
            Self::CrLf => "\r\n",
            Self::Lf => "\n",
            Self::Cr => "\r",
        }
    }
}

#[derive(Default)]
pub struct Document {
    pub path: Option<PathBuf>,
    pub encoding: Encoding,
    text: String,
    endings: Vec<Ending>,
}

impl Document {
    pub fn open(path: &Path, use_windows_1254: bool) -> io::Result<Self> {
        let path = std::path::absolute(path)?;
        let file = File::open(&path)?;
        if !file.metadata()?.is_file() {
            return Err(invalid("Yalnızca normal dosyalar açılabilir."));
        }
        let mut bytes = Vec::new();
        file.take(MAX_FILE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        check_size(&bytes)?;

        let (encoding, content) = if use_windows_1254 {
            (Encoding::Windows1254, bytes.as_slice())
        } else if let Some(content) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
            (Encoding::Utf8Bom, content)
        } else if let Some(content) = bytes.strip_prefix(&[0xff, 0xfe]) {
            (Encoding::Utf16Le, content)
        } else if let Some(content) = bytes.strip_prefix(&[0xfe, 0xff]) {
            (Encoding::Utf16Be, content)
        } else {
            (Encoding::Utf8, bytes.as_slice())
        };
        let (text, endings) = normalize(&encoding.decode(content)?);
        Ok(Self {
            path: Some(path),
            encoding,
            text,
            endings,
        })
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn ending_label(&self) -> &'static str {
        let ending = self.endings.first().copied().unwrap_or(Ending::CrLf);
        if self.endings.iter().any(|&other| other != ending) {
            return "Karışık";
        }
        match ending {
            Ending::CrLf => "CRLF",
            Ending::Lf => "LF",
            Ending::Cr => "CR",
        }
    }

    pub fn save(&mut self, path: &Path, text: String, encoding: Encoding) -> io::Result<()> {
        let path = std::path::absolute(path)?;
        let endings = self.endings_for(&text);
        let mut content = String::with_capacity(text.len());
        let mut lines = text.split('\n');
        content.push_str(lines.next().unwrap_or_default());
        for (ending, line) in endings.iter().zip(lines) {
            content.push_str(ending.as_str());
            content.push_str(line);
        }
        let bytes = encoding.encode(&content)?;
        check_size(&bytes)?;
        write_safely(&path, &bytes)?;
        self.path = Some(path);
        self.encoding = encoding;
        self.text = text;
        self.endings = endings;
        Ok(())
    }

    fn preferred_ending(&self) -> Ending {
        let preferred = self.endings.first().copied().unwrap_or(Ending::CrLf);
        let mut counts = [0usize; 3];
        for ending in &self.endings {
            counts[*ending as usize] += 1;
        }
        [preferred, Ending::CrLf, Ending::Lf, Ending::Cr]
            .into_iter()
            .min_by_key(|&ending| std::cmp::Reverse(counts[ending as usize]))
            .unwrap_or(preferred)
    }

    fn endings_for(&self, text: &str) -> Vec<Ending> {
        let count = text.bytes().filter(|&byte| byte == b'\n').count();
        let preferred = self.preferred_ending();
        let mut endings = vec![preferred; count];
        if self.endings.iter().all(|&ending| ending == preferred) {
            return endings;
        }

        // Preserve shared lines at both ends of an edit and reuse surviving
        // separators in the changed region in their original order.
        let prefix = self
            .text
            .split('\n')
            .zip(text.split('\n'))
            .take_while(|(old, new)| old == new)
            .count()
            .min(self.endings.len())
            .min(count);
        let suffix = self
            .text
            .rsplit('\n')
            .zip(text.rsplit('\n'))
            .take_while(|(old, new)| old == new)
            .count()
            .min(self.endings.len() - prefix)
            .min(count - prefix);
        let shared = (self.endings.len() - suffix).min(count - suffix);
        endings[..shared].copy_from_slice(&self.endings[..shared]);
        endings[count - suffix..].copy_from_slice(&self.endings[self.endings.len() - suffix..]);
        endings
    }
}

fn normalize(text: &str) -> (String, Vec<Ending>) {
    let mut normalized = String::with_capacity(text.len());
    let mut endings = Vec::new();
    let mut start = 0;
    let mut breaks = text.match_indices(['\r', '\n']).peekable();
    while let Some((index, separator)) = breaks.next() {
        normalized.push_str(&text[start..index]);
        normalized.push('\n');
        start = index + 1;
        let ending = match separator {
            "\r" if breaks.peek() == Some(&(start, "\n")) => {
                breaks.next();
                start += 1;
                Ending::CrLf
            }
            "\r" => Ending::Cr,
            _ => Ending::Lf,
        };
        endings.push(ending);
    }
    normalized.push_str(&text[start..]);
    (normalized, endings)
}

fn check_size(bytes: &[u8]) -> io::Result<()> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(invalid(
            "Bu sürüm en fazla 16 MiB boyutundaki metin dosyalarını destekliyor.",
        ));
    }
    Ok(())
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub(crate) fn write_safely(path: &Path, bytes: &[u8]) -> io::Result<()> {
    // Resolve existing links so saving edits the target instead of replacing
    // the link. Keep the temporary file on the destination volume.
    let destination = match fs::symlink_metadata(path) {
        Ok(_) => fs::canonicalize(path)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => path.to_owned(),
        Err(error) => return Err(error),
    };
    let parent = destination
        .parent()
        .ok_or_else(|| invalid("Hedef klasör bulunamadı."))?;
    let mut temporary = NamedTempFile::new_in(parent)?;
    temporary.write_all(bytes)?;
    temporary.as_file().sync_all()?;
    temporary
        .persist(destination)
        .map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_supported_encodings_and_line_endings_after_edit() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Örnek dosya.txt");
        for encoding in [
            Encoding::Utf8,
            Encoding::Utf8Bom,
            Encoding::Utf16Le,
            Encoding::Utf16Be,
            Encoding::Windows1254,
        ] {
            let source = "İlk satır\r\nİkinci\nÜçüncü\r";
            fs::write(&path, encoding.encode(source).unwrap()).unwrap();
            let mut document = Document::open(&path, encoding == Encoding::Windows1254).unwrap();
            assert_eq!(document.encoding, encoding);
            assert_eq!(document.text(), "İlk satır\nİkinci\nÜçüncü\n");
            let edited = document.text().replace("İkinci", "Şu satır");
            document.save(&path, edited, encoding).unwrap();
            assert_eq!(
                fs::read(&path).unwrap(),
                encoding
                    .encode(&source.replace("İkinci", "Şu satır"))
                    .unwrap()
            );
        }
    }

    #[test]
    fn encoding_error_preserves_original_file_and_document() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("legacy.txt");
        let original = b"legacy\r\n";
        fs::write(&path, original).unwrap();
        let mut document = Document::open(&path, true).unwrap();
        let error = document
            .save(&path, "emoji 😀\n".into(), Encoding::Windows1254)
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(document.text(), "legacy\n");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[test]
    fn destination_error_leaves_no_temporary_file() {
        let folder = tempfile::tempdir().unwrap();
        let destination = folder.path().join("directory.txt");
        fs::create_dir(&destination).unwrap();
        let marker = destination.join("original.txt");
        fs::write(&marker, b"original").unwrap();

        let mut document = Document::default();
        assert!(
            document
                .save(&destination, "new\n".into(), Encoding::Utf8)
                .is_err()
        );
        assert_eq!(fs::read(&marker).unwrap(), b"original");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
        assert!(document.path.is_none());
    }
}
