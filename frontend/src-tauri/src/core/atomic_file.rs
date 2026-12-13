//! Substituição de um arquivo completo, no mesmo sistema de arquivos do destino.
use std::{fs, io::{self, Write}, path::Path};

pub(super) fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    stage(path, |file| file.write_all(bytes), |temp| fs::rename(temp, path), Some(path))
}

/// Prepara um arquivo uma vez e escolhe um destino que ainda não existe.
pub(super) fn create_unique(
    first: &Path,
    fill: impl FnOnce(&mut fs::File) -> io::Result<()>,
    mut candidate: impl FnMut(usize) -> std::path::PathBuf,
) -> io::Result<std::path::PathBuf> {
    stage(first, fill, |temp| {
        for attempt in 1..=usize::MAX {
            let path = candidate(attempt);
            let result = match fs::hard_link(temp, &path) {
                Err(error) if matches!(error.kind(), io::ErrorKind::Unsupported | io::ErrorKind::PermissionDenied) => {
                    copy_new(temp, &path)
                }
                result => result,
            };
            match result {
                Ok(()) => return Ok(path),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(io::ErrorKind::AlreadyExists, "Sem nome disponível"))
    }, None)
}

// Alguns volumes não oferecem hard links. Neles, reserva-se o destino sem sobrescrever.
fn copy_new(source: &Path, destination: &Path) -> io::Result<()> {
    let mut source = fs::File::open(source)?;
    let mut file = open_new(destination)?;
    let result = (|| {
        io::copy(&mut source, &mut file)?;
        file.set_permissions(source.metadata()?.permissions())?;
        file.sync_all()
    })();
    drop(file);
    if result.is_err() {
        let _ = fs::remove_file(destination);
    }
    result
}

fn open_new(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

fn stage<T>(
    path: &Path,
    fill: impl FnOnce(&mut fs::File) -> io::Result<()>,
    publish: impl FnOnce(&Path) -> io::Result<T>,
    preserve_mode: Option<&Path>,
) -> io::Result<T> {
    let temp = path.with_file_name(format!(".ayla-{}.tmp", super::store::id()));
    // Só limpar depois que esta chamada tiver criado o arquivo.
    let mut file = open_new(&temp)?;
    let result = (|| {
        fill(&mut file)?;
        if let Some(metadata) = preserve_mode.and_then(|p| fs::symlink_metadata(p).ok()) {
            if metadata.is_file() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    file.set_permissions(fs::Permissions::from_mode(metadata.permissions().mode() & 0o777))?;
                }
                #[cfg(not(unix))]
                file.set_permissions(metadata.permissions())?;
            }
        }
        file.sync_all()?;
        drop(file);
        publish(&temp)
    })();
    let _ = fs::remove_file(temp);
    result
}
