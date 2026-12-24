//! 公共 POSIX Shell 安全转义工具，供 SSH / 宝塔 / 监控 / 远程日志 / 远程终端统一复用。

/// POSIX Shell 单引号安全转义（仅用于独立 shell 词或变量赋值）
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sh_quote_escapes_single_quotes_safely() {
        assert_eq!(sh_quote("/opt/app"), "'/opt/app'");
        assert_eq!(sh_quote("a'b"), "'a'\\''b'");
        assert_eq!(sh_quote("$(id)"), "'$(id)'");
    }
}
