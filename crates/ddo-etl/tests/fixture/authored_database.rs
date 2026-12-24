use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use tempfile::NamedTempFile;

fn authored_database_path() -> &'static Path {
    static BUILT_ONCE: OnceLock<PathBuf> = OnceLock::new();
    BUILT_ONCE.get_or_init(|| {
        let path_reused_by_every_run = std::env::current_exe().unwrap().with_extension("authored.db");
        let unfinished_build = NamedTempFile::new_in(path_reused_by_every_run.parent().unwrap()).unwrap();
        let mut db = Connection::open(unfinished_build.path()).unwrap();
        ddo_etl::tree::build_from_data(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data"), &mut db).unwrap();
        db.close().unwrap();
        unfinished_build.persist(&path_reused_by_every_run).unwrap();
        path_reused_by_every_run
    })
}

pub(crate) fn read_only_authored_database() -> Connection {
    Connection::open_with_flags(authored_database_path(), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
}
