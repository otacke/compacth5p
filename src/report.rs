//! Result of a compaction run and the human-readable success message.

use std::cmp::Ordering;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub input_size: u64,
    pub output_size: u64,
    pub libraries_removed: usize,
    pub duplicates_removed: usize,
    /// Non-fatal problems (e.g. unknown top-level folders). Shells show these separately
    /// from the success message (CLI: stderr).
    pub warnings: Vec<String>,
}

impl Report {
    /// Size reduction in percent; negative if the output is larger than the input.
    pub fn reduction_percent(&self) -> f64 {
        if self.input_size == 0 {
            return 0.0;
        }
        (self.input_size as f64 - self.output_size as f64) / self.input_size as f64 * 100.0
    }

    /// The success message (sizes, percentage, duplicate and library notes).
    /// The notes only appear when the respective count is greater than zero.
    pub fn format(&self) -> String {
        let mut out = format!("Input:  {} bytes\n", with_commas(self.input_size));
        let output = with_commas(self.output_size);
        match self.output_size.cmp(&self.input_size) {
            Ordering::Less => {
                let pct = percent(self.input_size - self.output_size, self.input_size);
                out.push_str(&format!("Output: {output} bytes ({pct:.1}% smaller)\n"));
            }
            Ordering::Greater => {
                let pct = percent(self.output_size - self.input_size, self.input_size);
                out.push_str(&format!("Output: {output} bytes ({pct:.1}% larger)\n"));
            }
            Ordering::Equal => out.push_str(&format!("Output: {output} bytes (no size change)\n")),
        }
        if self.duplicates_removed > 0 {
            out.push_str(&format!(
                "{} files could be removed as duplicates.\n",
                self.duplicates_removed
            ));
        }
        if self.libraries_removed > 0 {
            out.push_str(&format!(
                "{} libraries have been removed. Note that the platform that this file is \
                 supposed to be uploaded to needs to have these libraries installed already in \
                 their respective major/minor version, or the file cannot be uploaded.\n",
                self.libraries_removed
            ));
        }
        out
    }
}

fn percent(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        part as f64 / whole as f64 * 100.0
    }
}

/// 642431 -> "642,431"
fn with_commas(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(input: u64, output: u64, libs: usize, dups: usize) -> Report {
        Report {
            input_size: input,
            output_size: output,
            libraries_removed: libs,
            duplicates_removed: dups,
            warnings: vec![],
        }
    }

    #[test]
    fn commas() {
        assert_eq!(with_commas(0), "0");
        assert_eq!(with_commas(999), "999");
        assert_eq!(with_commas(1000), "1,000");
        assert_eq!(with_commas(642431), "642,431");
        assert_eq!(with_commas(1_000_000), "1,000,000");
    }

    #[test]
    fn smaller() {
        let s = report(1000, 500, 0, 0).format();
        assert!(s.contains("Input:  1,000 bytes"));
        assert!(s.contains("Output: 500 bytes (50.0% smaller)"));
        assert!(!s.contains("libraries") && !s.contains("duplicates"));
    }

    #[test]
    fn larger_and_equal() {
        assert!(report(100, 150, 0, 0).format().contains("(50.0% larger)"));
        assert!(report(100, 100, 0, 0).format().contains("(no size change)"));
    }

    #[test]
    fn notes_only_when_counts_positive() {
        let s = report(1000, 500, 5, 2).format();
        assert!(s.contains("2 files could be removed as duplicates."));
        assert!(s.contains("5 libraries have been removed."));
        assert!(s.contains("or the file cannot be uploaded."));
    }
}
