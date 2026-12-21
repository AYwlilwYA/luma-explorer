use crate::{ButtonTone, LumaCanvas, LumaPalette, RectF, TextStyle};

pub const WIDTH: f32 = 564.;
pub const HEIGHT: f32 = 387.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Trial,
    Install,
    Configure,
    Stop,
    Back,
    Locate,
    Proceed,
    Cancel,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Welcome,
    Installer,
    Confirm,
    Installed,
    Running,
    Working,
}

#[derive(Default)]
pub struct Interaction {
    pub hot: Option<Choice>,
    pub down: Option<Choice>,
    pub focus: Option<Choice>,
}

impl Page {
    fn buttons(self) -> &'static [(Choice, &'static str)] {
        use Choice::*;
        match self {
            Self::Installer => &[(Proceed, "安装并体验"), (Cancel, "取消")],
            Self::Welcome => &[(Trial, "体验 15 分钟"), (Install, "安装到本机")],
            Self::Confirm => &[(Install, "确认安装"), (Back, "返回")],
            Self::Installed => &[
                (Trial, "体验 15 分钟"),
                (Configure, "系统接管"),
                (Locate, "安装目录"),
            ],
            Self::Running => &[(Stop, "退出并恢复")],
            Self::Working => &[],
        }
    }
    fn rect(self, i: usize) -> RectF {
        let w = (WIDTH - 52.) / self.buttons().len().max(2) as f32 - 10.;
        RectF::new(31. + (w + 10.) * i as f32, 285., w, 40.)
    }
    pub fn hit(self, x: f32, y: f32) -> Option<Choice> {
        self.buttons()
            .iter()
            .enumerate()
            .find(|(i, _)| self.rect(*i).contains(x, y))
            .map(|(_, b)| b.0)
    }
    pub fn cycle(self, at: Option<Choice>) -> Option<Choice> {
        let b = self.buttons();
        if b.is_empty() {
            return None;
        }
        Some(
            b[b.iter()
                .position(|v| Some(v.0) == at)
                .map_or(0, |i| (i + 1) % b.len())]
            .0,
        )
    }
    pub fn draw(self, c: &LumaCanvas, interaction: &Interaction, status: &str) {
        let p = LumaPalette::dark();
        c.begin_draw(p.window_bg);
        let (title, intro, rows) = match self {
            Self::Installer => (
                "欢迎使用 Luma",
                "安装后，先体验 15 分钟的 Luma 桌面。",
                [
                    ("随时返回 Windows", "临时切换任务栏与 Dock。点击「退出并恢复」或按 Ctrl + Alt + Q。"),
                    ("由你选择接管范围", "终端、任务管理器、桌面和文件管理器可自由搭配。正式启用桌面后可随登录启动。"),
                ],
            ),
            Self::Welcome => (
                "欢迎使用 Luma",
                "先看看新的桌面，再决定是否安装。",
                [
                    ("临时体验", "仅切换任务栏与 Dock，15 分钟后自动还原。"),
                    (
                        "正式安装",
                        "安装到当前用户目录，再选择任务栏、桌面和文件夹接管。",
                    ),
                ],
            ),
            Self::Confirm => (
                "确认安装",
                "安装与启用分开进行，完成后再选择接管范围。",
                [
                    (
                        "仅当前用户",
                        "安装到 %LOCALAPPDATA%\\Programs\\Luma-r266，并创建开始菜单快捷方式。",
                    ),
                    (
                        "由你决定何时启动",
                        "体验不自启。正式启用桌面后默认随 Explorer 启动，可在设置关闭。",
                    ),
                ],
            ),
            Self::Installed => (
                "Luma 已安装",
                "从开始菜单的「Luma 桌面」可以再次进入这里。",
                [
                    (
                        "开始使用",
                        "体验会自动结束。在「系统接管」选择范围，按 Ctrl + Alt + Q 退出。",
                    ),
                    (
                        "文件夹关联",
                        "启用后退出仍然有效，可随时解除。通过系统「应用」卸载时自动还原。",
                    ),
                ],
            ),
            Self::Running => (
                "正在体验 Luma",
                "保留此窗口即可查看剩余时间，最小化后可从 Dock 返回。",
                [
                    (
                        "随时返回 Windows",
                        "点击下方按钮、关闭此窗口或按 Ctrl + Alt + Q。",
                    ),
                    (
                        "体验结束后",
                        "任务栏自动恢复。想继续使用，可在主界面选择「系统接管」。",
                    ),
                ],
            ),
            Self::Working => (
                "正在处理",
                "操作完成后将自动返回。",
                [
                    ("Luma", "正在准备所需文件或等待桌面恢复。"),
                    ("提示", "请保留此窗口。"),
                ],
            ),
        };
        c.draw_text_vcenter(
            title,
            RectF::new(31., 21., 510., 38.),
            TextStyle::Title,
            p.text_primary,
        );
        c.draw_text_vcenter(
            intro,
            RectF::new(32., 62., 506., 24.),
            TextStyle::Body,
            p.text_secondary,
        );
        for (i, (head, sub)) in rows.into_iter().enumerate() {
            let y = 102. + i as f32 * 84.;
            c.fill_rounded(RectF::new(31., y, 502., 73.), 12., p.card_bg);
            c.draw_text_vcenter(
                head,
                RectF::new(47., y + 8., 465., 23.),
                TextStyle::BodyBold,
                p.text_primary,
            );
            c.draw_text_vcenter(
                sub,
                RectF::new(47., y + 35., 473., 24.),
                TextStyle::Caption,
                p.text_secondary,
            );
        }
        for (i, &(action, name)) in self.buttons().iter().enumerate() {
            let r = self.rect(i);
            let hot = interaction.hot == Some(action) || interaction.focus == Some(action);
            c.draw_button(
                r,
                name,
                if i == 0 {
                    ButtonTone::Primary
                } else {
                    ButtonTone::Secondary
                },
                &p,
                hot as u8 as f32,
                (interaction.down == Some(action)) as u8 as f32,
                1.,
            );
            if interaction.focus == Some(action) {
                c.stroke_rounded(r, 7., 1.5, p.text_primary);
            }
        }
        c.draw_text_vcenter(
            status,
            RectF::new(31., 338., 502., 29.),
            TextStyle::Caption,
            p.text_secondary,
        );
        let _ = c.end_draw();
    }
}
#[test]
fn trial_never_defaults_to_install() {
    assert_eq!(Page::Installer.hit(130.,300.), Some(Choice::Proceed));
    assert_eq!(Page::Installed.cycle(None), Some(Choice::Trial));
    assert_eq!(Page::Welcome.cycle(None), Some(Choice::Trial));
    assert_eq!(Page::Welcome.hit(42., 300.), Some(Choice::Trial));
    assert_eq!(Page::Confirm.hit(295., 300.), Some(Choice::Back));
    assert_eq!(Page::Working.hit(42., 300.), None);
}
