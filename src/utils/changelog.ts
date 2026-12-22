/**
 * 内置更新日志（CHANGELOG.md）解析工具
 *
 * NOTE: 通过 Vite ?raw 在构建期将根目录 CHANGELOG.md 静态内联至前端包中，
 *       保证离线环境与设置页零延迟查阅当前版本及全部历史版本更新内容。
 */
import changelogRaw from "../../CHANGELOG.md?raw";

export interface ChangelogEntry {
  /** 语义化版本号（不含 v 前缀），如 0.3.5 */
  version: string;
  /** 发布日期，如 2026-12-22 */
  date: string;
  /** 该版本对应的原始 Markdown 更新内容 */
  body: string;
}

/** 匹配 Keep a Changelog 版本标题行：## [0.3.5] - 2026-12-22 */
const VERSION_HEADING_RE = /^##\s+\[?v?(\d+\.\d+\.\d+(?:-[^\s\]]+)?)\]?(?:\s*[-–—]\s*(\d{4}-\d{2}-\d{2}))?\s*$/i;

/**
 * 解析 Keep a Changelog 格式的 Markdown 文本为结构化版本列表
 * @param raw 原始 CHANGELOG.md 文本
 * @returns 按发布时间倒序排列的版本条目数组
 */
export function parseChangelog(raw: string): ChangelogEntry[] {
  if (!raw || !raw.trim()) return [];

  const lines = raw.replace(/\r\n?/g, "\n").split("\n");
  const entries: ChangelogEntry[] = [];
  let current: { version: string; date: string; bodyLines: string[] } | null = null;

  for (const line of lines) {
    const match = line.trim().match(VERSION_HEADING_RE);
    if (match) {
      if (current) {
        entries.push({
          version: current.version,
          date: current.date,
          body: current.bodyLines.join("\n").trim(),
        });
      }
      current = {
        version: match[1],
        date: match[2] ?? "",
        bodyLines: [],
      };
      continue;
    }

    if (current) {
      current.bodyLines.push(line);
    }
  }

  if (current) {
    entries.push({
      version: current.version,
      date: current.date,
      body: current.bodyLines.join("\n").trim(),
    });
  }

  return entries;
}

/** 已解析的内置全量版本更新日志（模块加载时仅解析一次） */
export const CHANGELOG_ENTRIES: ChangelogEntry[] = parseChangelog(changelogRaw);

/**
 * 查找指定版本号对应的更新日志条目
 * @param version 版本号（允许带或不带 v 前缀）
 * @returns 匹配的版本条目，未找到返回 null
 */
export function findChangelogByVersion(version: string): ChangelogEntry | null {
  const normalized = version.trim().replace(/^v/i, "");
  return CHANGELOG_ENTRIES.find((entry) => entry.version === normalized) ?? null;
}
