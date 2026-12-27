//! Normalization of error reports for test expectations.

use regex::Regex;
use std::sync::LazyLock;

/// Width of the line-number column after realignment.
const MARGIN_WIDTH: usize = 5;

/// Hide the line numbers of the standard library in an error report, so that test expectations
/// don't change whenever lines are added to or removed from it. Margin is realigned to a fixed
/// width.
pub fn hide_stdlib_lines(report: &str) -> String {
    static HEADER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(┌─ <stdlib/[^>]+>):\d+:").unwrap());
    static MARGIN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^ *(?<number>\d*)(?<rest> (?:│|·|=|┌─).*)$").unwrap());

    let mut in_stdlib = false;
    let mut lines = Vec::new();

    for line in report.split('\n') {
        let Some(caps) = MARGIN.captures(line) else {
            lines.push(line.to_owned());
            continue;
        };
        let (number, rest) = (&caps["number"], &caps["rest"]);

        // Each excerpt opens with a `┌─ <file>` header.
        if rest.starts_with(" ┌─") {
            in_stdlib = rest.starts_with(" ┌─ <stdlib/");
        }

        let number = if in_stdlib && !number.is_empty() {
            "#"
        } else {
            number
        };
        let rest = HEADER.replace(rest, "$1:#:");
        lines.push(format!("{number:>MARGIN_WIDTH$}{rest}"));
    }

    lines.join("\n")
}
