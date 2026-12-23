//! Moves files the user asked to delete to the system Trash / Recycle Bin, so a mistake can
//! be undone. On macOS through NSFileManager (Finder scripting would ask for Automation access).

use std::path::Path;

pub fn to_trash(p: &Path) -> Result<(), String> {
    #[allow(unused_mut)]
    let mut ctx = ::trash::TrashContext::default();
    #[cfg(target_os = "macos")]
    {
        use ::trash::macos::{DeleteMethod, TrashContextExtMacos};
        ctx.set_delete_method(DeleteMethod::NsFileManager);
    }
    ctx.delete(p).map_err(|e| e.to_string())
}
