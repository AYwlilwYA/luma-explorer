use std::path::PathBuf;

#[derive(Debug, Clone)]
pub(crate) struct TransferSources(Vec<PathBuf>);

impl TransferSources {
    pub(crate) fn validate(paths: &[PathBuf]) -> Result<(), &'static str> {
        if paths.is_empty() {
            return Err("未找到有效的源项目");
        }
        // 仅检查路径组成，不访问设备或网络共享。
        if paths.iter().any(|path| path.file_name().is_none()) {
            return Err("无法复制或移动根目录，请先打开目录，再选择其中的项目");
        }
        Ok(())
    }

    pub(crate) fn new(paths: Vec<PathBuf>) -> Result<Self, &'static str> {
        Self::validate(&paths)?;
        Ok(Self(paths))
    }

    pub(crate) fn as_slice(&self) -> &[PathBuf] {
        &self.0
    }

    pub(crate) fn into_paths(self) -> Vec<PathBuf> {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drive_and_share_roots_cannot_start_a_transfer() {
        for root in [
            r"C:\",
            "D:/",
            "Z:",
            r"\",
            r"\\server\share",
            r"\\server\share\",
            "//server/share/",
            r"\\?\C:\",
            r"\\?\UNC\server\share\",
            r"\\?\Volume{00000000-0000-0000-0000-000000000000}\",
            r"\\.\C:\",
            r"C:\.",
            r"C:\folder\..",
            r"\\server\share\.",
            "",
            ".",
            "..",
        ] {
            let batch = vec![PathBuf::from(root)];
            assert!(TransferSources::validate(&batch).is_err(), "{root}");
            assert!(TransferSources::new(batch).is_err(), "{root}");
        }
        assert!(TransferSources::new(Vec::new()).is_err());
    }

    #[test]
    fn mixed_selection_is_rejected_before_any_item_is_processed() {
        for i in 0..=2 {
            let mut batch = vec![PathBuf::from(r"C:\data"), PathBuf::from(r"D:\file.txt")];
            batch.insert(i, PathBuf::from(r"\\server\share"));
            assert!(TransferSources::validate(&batch).is_err());
            assert!(TransferSources::new(batch).is_err());
        }
    }

    #[test]
    fn named_sources_preserve_order_and_spelling() {
        let batch = [
            r"C:\data\",
            r"D:\file.txt",
            r"\\server\share\folder",
            r"\\?\C:\file.txt",
            r"\\?\UNC\server\share\folder\",
            r"C:\中文目录",
            "relative",
            ".hidden",
        ]
        .map(PathBuf::from)
        .to_vec();
        let checked = TransferSources::new(batch.clone()).unwrap();
        assert_eq!(checked.as_slice(), batch);
        assert_eq!(checked.into_paths(), batch);
    }
}
