#[cfg(unix)]
use std::collections::HashMap;
#[cfg(unix)]
use std::time::Instant;

#[cfg(unix)]
use gwae_layout::{Layout, PaneId};
#[cfg(unix)]
use gwae_term::TermGrid;

#[cfg(unix)]
use super::pty::PtyPane;

#[cfg(unix)]
pub(crate) fn perform_reload(
    layout: &Layout,
    panes: &HashMap<PaneId, PtyPane>,
    spawn_dir: Option<&std::path::Path>,
    hatchery_owner: Option<PaneId>,
    boot: Instant,
) -> Result<std::convert::Infallible, String> {
    let exe = crate::reload::own_path()?;
    let mut handover_panes = Vec::new();
    for (pid, pane) in panes {
        let Some(fd) = pane.master.raw_fd() else {
            return Err(format!("pane {pid} has no fd to hand over"));
        };
        let (cols, rows) = {
            let sz = pane.grid.size();
            (sz.cols, sz.rows)
        };
        handover_panes.push(crate::reload::PaneHandover {
            id: *pid,
            fd,
            pid: pane.child.process_id(),
            cols,
            rows,
        });
    }
    handover_panes.sort_by_key(|p| p.id);
    let handover = crate::reload::Handover {
        layout: layout.clone(),
        panes: handover_panes,
        spawn_dir: spawn_dir.map(|p| p.to_path_buf()),
        from: exe.clone(),
        boot_ago_ms: boot.elapsed().as_millis().min(u64::MAX as u128) as u64,
        hatchery_owner,
    };
    crate::reload::exec_into(&exe, &handover)
}
