use std::{
    env, fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};
pub fn prism() -> PathBuf {
    PathBuf::from(env::var_os("HOME").unwrap()).join(".local/share/PrismLauncher")
}
pub struct TempDir(pub PathBuf);
impl TempDir {
    pub fn new() -> Self {
        let p = env::temp_dir().join(format!(
            "bta-core-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
