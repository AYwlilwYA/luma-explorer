//! Dock 窗口与预览菜单共用的有序动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DockWindowAction {
    ToggleMinimized,
    MoveToScreen,
    TogglePinned,
    CycleAlias,
    Reopen,
    OpenLocation,
    Close,
}

impl DockWindowAction {
    pub(crate) fn rows(monitors: usize) -> &'static [Self] {
        use DockWindowAction::*;
        if monitors > 1 {
            &[ToggleMinimized, MoveToScreen, TogglePinned, CycleAlias, Reopen, OpenLocation, Close]
        } else {
            &[ToggleMinimized, TogglePinned, CycleAlias, Reopen, OpenLocation, Close]
        }
    }

    pub(crate) fn label(self, minimized: bool, pinned: bool, alias: &str, count: usize) -> String {
        match self {
            Self::ToggleMinimized if minimized => "还原窗口".into(),
            Self::ToggleMinimized => "最小化窗口".into(),
            Self::MoveToScreen => "移动到屏幕  ▸".into(),
            Self::TogglePinned if pinned => "从 Dock 取消固定".into(),
            Self::TogglePinned => "固定到 Dock".into(),
            Self::CycleAlias => format!("切换临时标签 ({alias})"),
            Self::Reopen => "再次打开应用".into(),
            Self::OpenLocation => "打开文件所在位置".into(),
            Self::Close if count > 1 => format!("\x1f关闭所有窗口 ({count})"),
            Self::Close => "\x1f关闭窗口".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::DockWindowAction::{self, *};

    #[test]
    fn single_screen_keeps_pin_and_close_actions_aligned() {
        for count in [0, 1] {
            let rows = DockWindowAction::rows(count);
            assert_eq!(rows, &[ToggleMinimized, TogglePinned, CycleAlias, Reopen, OpenLocation, Close]);
            assert_eq!(rows[1].label(false, true, "", 1), "从 Dock 取消固定");
            assert_eq!(rows[5].label(false, false, "", 4), "\x1f关闭所有窗口 (4)");
            assert_eq!(rows.get(6), None);
        }
    }

    #[test]
    fn multiple_screens_insert_only_the_picker() {
        for count in [2, 3] {
            let rows = DockWindowAction::rows(count);
            assert_eq!(rows[1], MoveToScreen);
            assert_eq!(rows[1].label(false, false, "", 1), "移动到屏幕  ▸");
            assert_eq!(rows[2].label(false, false, "", 1), "固定到 Dock");
            assert_eq!(rows.iter().copied().filter(|a| *a != MoveToScreen).collect::<Vec<_>>(),
                DockWindowAction::rows(1));
        }
    }
}
