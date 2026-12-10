//! Substituição de um arquivo completo, no mesmo sistema de arquivos do destino.
use std::{fs, io::{self, Write}, path::Path};

pub(super) fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temp = path.with_file_name(format!(".ayla-{}.tmp", super::store::id()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    // Só limpar depois que esta chamada tiver criado o arquivo.
    let mut file = options.open(&temp)?;
    let result = (|| {
        file.write_all(bytes)?;
        if let Ok(metadata) = fs::symlink_metadata(path) {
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
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}
