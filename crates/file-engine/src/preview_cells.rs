//! 工作表保留原始坐标，远端单元格不展开成矩形内存。
use super::{Error, Preview, Relaxed};
use std::{collections::BTreeMap, sync::atomic::AtomicBool};

#[derive(Debug, Default, Clone)]
pub struct SheetCells {
    cells: BTreeMap<(usize, usize), Box<str>>,
    height: usize,
    width: usize,
}
impl SheetCells {
    pub fn height(&self) -> usize {
        self.height
    }
    pub fn width(&self) -> usize {
        self.width
    }
    pub fn value(&self, r: usize, c: usize) -> &str {
        self.cells.get(&(r, c)).map_or("", AsRef::as_ref)
    }
    pub fn selected(&self, pos: Option<(usize, usize)>) -> Option<&str> {
        let (r, c) = pos?;
        (r < self.height && c < self.width).then(|| self.value(r, c))
    }
    pub fn tsv(&self) -> Option<String> {
        // 稀疏表可能有数十亿空格。拒绝超大矩形，不将错位或截断数据放进剪贴板。
        const MAX: usize = 16 << 20;
        let stride = self.width.checked_add(1)?;
        if self.height.checked_mul(stride)? > MAX {
            return None;
        }
        let mut out = String::new();
        let mut row = 0;
        let mut col = 0;
        for (&(r, c), v) in &self.cells {
            while row < r {
                out.extend(std::iter::repeat_n('\t', self.width - 1 - col));
                out.push_str("\r\n");
                row += 1;
                col = 0;
            }
            out.extend(std::iter::repeat_n('\t', c - col));
            col = c;
            if v.contains(['\t', '\n', '\r', '"']) {
                out.push('"');
                out.push_str(&v.replace('"', "\"\""));
                out.push('"');
            } else {
                out.push_str(v);
            }
            if out.len() > MAX {
                return None;
            }
        }
        if self.width > 0 {
            out.extend(std::iter::repeat_n('\t', self.width - 1 - col));
        }
        (out.len() <= MAX).then_some(out)
    }
    fn put(&mut self, r: usize, c: usize, value: String) {
        if value.is_empty() {
            return;
        }
        self.height = self.height.max(r + 1);
        self.width = self.width.max(c + 1);
        self.cells.insert((r, c), value.into_boxed_str());
    }
}

pub(super) fn collect_sheet<'a>(
    sheet: String,
    sheet_index: u16,
    sheet_count: u32,
    cancel: &AtomicBool,
    mut next: impl FnMut() -> Result<Option<calamine::Cell<calamine::DataRef<'a>>>, Error>,
) -> Result<Preview, Error> {
    let mut rows = SheetCells::default();
    let mut remaining = 16usize << 20;
    let mut truncated = false;
    let mut seen = 0;
    loop {
        if cancel.load(Relaxed) {
            return Err(Error::Cancelled);
        }
        let Some(cell) = next()? else { break };
        seen += 1;
        if seen > 1_048_576 || rows.cells.len() >= 524_288 {
            truncated = true;
            break;
        }
        let (r, c) = cell.get_position();
        if r >= 1_048_576 || c >= 16384 {
            truncated = true;
            continue;
        }
        let value = calamine::Data::from(cell.get_value().clone()).to_string();
        if value.len() > remaining {
            truncated = true;
            break;
        }
        remaining -= value.len();
        rows.put(r as usize, c as usize, value);
    }
    tracing::debug!(target:"file_engine::preview::sheet",cells=rows.cells.len(),rows=rows.height,cols=rows.width,truncated,"sheet");
    Ok(Preview::Table {
        sheet,
        sheet_index,
        sheet_count,
        rows,
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sparse_sheet_does_not_expand_empty_rectangles() {
        let mut rows = SheetCells::default();
        rows.put(0, 0, "first".into());
        rows.put(1048575, 16383, "尾格".into());
        assert_eq!(rows.cells.len(), 2);
        assert_eq!(rows.selected(Some((1048575, 16383))), Some("尾格"));
        assert_eq!(rows.selected(Some((1048575, 0))), Some(""));
        assert_eq!(rows.tsv(), None);
    }
    #[test]
    fn worksheet_copy_keeps_empty_cells_and_embedded_separators() {
        let mut rows = SheetCells::default();
        rows.put(0, 0, "编号".into());
        rows.put(0, 2, "备注".into());
        rows.put(1, 0, "1".into());
        rows.put(1, 1, "a\tb".into());
        rows.put(1, 2, "c\n\"d\"".into());
        rows.put(3, 1, "尾".into());
        assert_eq!(
            rows.tsv().as_deref(),
            Some("编号\t\t备注\r\n1\t\"a\tb\"\t\"c\n\"\"d\"\"\"\r\n\t\t\r\n\t尾\t")
        );
    }
}
