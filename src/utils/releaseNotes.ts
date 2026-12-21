/**
 * 更新日志（Release Notes）轻量级结构化 Markdown 解析器
 *
 * NOTE: 采用纯前端 AST 解析 + Vue 模板声明式渲染，不使用 v-html，
 *       彻底规避 XSS 风险，同时零外部依赖。
 */

export type BadgeTone = "green" | "cyan" | "yellow" | "red" | "indigo" | "neutral";

export type InlineToken =
  | { type: "text"; text: string }
  | { type: "strong"; text: string }
  | { type: "em"; text: string }
  | { type: "code"; text: string }
  | { type: "link"; text: string; href: string };

export interface ListItemNode {
  tokens: InlineToken[];
  children: ListItemNode[];
}

export type ReleaseBlock =
  | { type: "heading"; level: number; text: string; tone?: BadgeTone }
  | { type: "list"; ordered: boolean; items: ListItemNode[] }
  | { type: "quote"; tokens: InlineToken[] }
  | { type: "hr" }
  | { type: "paragraph"; tokens: InlineToken[] };

/** 常见更新日志顶部冗余标题（弹窗外层已有「更新内容」标签，避免重复展示） */
const REDUNDANT_TOP_HEADING_RE = /^#{1,3}\s*(更新内容|更新日志|版本说明|Release\s+Notes|Changelog|What's\s+Changed)\s*$/i;

/**
 * 根据 Keep a Changelog 常见分类标题识别语义色调
 * @param title 标题文本
 * @returns 语义色调，未命中返回 undefined
 */
function detectHeadingTone(title: string): BadgeTone | undefined {
  const normalized = title.trim().toLowerCase();
  if (/^(新增|新功能|特性|added|feat|features?)/.test(normalized)) return "green";
  if (/^(优化|改进|变更|调整|提升|changed|improved?|enhancements?|perf)/.test(normalized)) return "cyan";
  if (/^(修复|bug\s*修复|问题修复|fixed|bug\s*fixes?)/.test(normalized)) return "yellow";
  if (/^(移除|删除|废弃|破坏性变更|removed|deprecated|breaking)/.test(normalized)) return "red";
  if (/^(文档|安全|下载|安装提示|docs?|security|download)/.test(normalized)) return "indigo";
  return undefined;
}

/**
 * 校验外部链接协议安全性，仅允许 http/https
 * @param rawHref 原始链接地址
 * @returns 合法 URL 或 null
 */
function sanitizeHref(rawHref: string): string | null {
  const trimmed = rawHref.trim();
  if (/^https?:\/\/\S+$/i.test(trimmed)) {
    return trimmed;
  }
  return null;
}

/**
 * 解析行内 Markdown 语法（行内代码、加粗、链接、斜体）
 * @param text 原始行内文本
 * @returns 行内 Token 列表
 */
export function parseInlineTokens(text: string): InlineToken[] {
  const tokens: InlineToken[] = [];
  // 按优先级依次匹配：`code` | [label](url) | **bold** | __bold__ | *italic*
  const pattern = /`([^`\n]+)`|\[([^\]\n]+)\]\(([^)\s]+)\)|\*\*([^*\n]+)\*\*|__([^_\n]+)__|\*([^*\n]+)\*/g;
  let lastIndex = 0;
  let match: RegExpExecArray | null;

  while ((match = pattern.exec(text)) !== null) {
    if (match.index > lastIndex) {
      tokens.push({ type: "text", text: text.slice(lastIndex, match.index) });
    }

    if (match[1] !== undefined) {
      tokens.push({ type: "code", text: match[1] });
    } else if (match[2] !== undefined && match[3] !== undefined) {
      const safeHref = sanitizeHref(match[3]);
      if (safeHref) {
        tokens.push({ type: "link", text: match[2], href: safeHref });
      } else {
        tokens.push({ type: "text", text: match[2] });
      }
    } else if (match[4] !== undefined) {
      tokens.push({ type: "strong", text: match[4] });
    } else if (match[5] !== undefined) {
      tokens.push({ type: "strong", text: match[5] });
    } else if (match[6] !== undefined) {
      tokens.push({ type: "em", text: match[6] });
    }

    lastIndex = pattern.lastIndex;
  }

  if (lastIndex < text.length) {
    tokens.push({ type: "text", text: text.slice(lastIndex) });
  }

  return tokens.length > 0 ? tokens : [{ type: "text", text }];
}

/**
 * 计算列表行前导缩进宽度（Tab 按 2 空格折算）
 */
function measureIndent(line: string): number {
  let width = 0;
  for (const ch of line) {
    if (ch === " ") width += 1;
    else if (ch === "\t") width += 2;
    else break;
  }
  return width;
}

interface RawListLine {
  indent: number;
  ordered: boolean;
  content: string;
}

function matchListLine(line: string): RawListLine | null {
  const unorderedMatch = line.match(/^([ \t]*)[-*+]\s+(.*)$/);
  if (unorderedMatch) {
    return {
      indent: measureIndent(unorderedMatch[1]),
      ordered: false,
      content: unorderedMatch[2].trim(),
    };
  }
  const orderedMatch = line.match(/^([ \t]*)\d+\.\s+(.*)$/);
  if (orderedMatch) {
    return {
      indent: measureIndent(orderedMatch[1]),
      ordered: true,
      content: orderedMatch[2].trim(),
    };
  }
  return null;
}

/**
 * 将平铺的缩进列表行构造成树形列表节点
 */
function buildListTree(entries: RawListLine[]): ListItemNode[] {
  const root: ListItemNode[] = [];
  const stack: Array<{ indent: number; node: ListItemNode }> = [];

  for (const entry of entries) {
    const node: ListItemNode = {
      tokens: parseInlineTokens(entry.content),
      children: [],
    };

    while (stack.length > 0 && stack[stack.length - 1].indent >= entry.indent) {
      stack.pop();
    }

    if (stack.length === 0) {
      root.push(node);
    } else {
      stack[stack.length - 1].node.children.push(node);
    }

    stack.push({ indent: entry.indent, node });
  }

  return root;
}

/**
 * 将更新日志 Markdown 文本解析为结构化块节点数组
 * @param rawBody 原始更新说明文本
 * @returns 解析后的块级节点列表
 */
export function parseReleaseNotes(rawBody?: string | null): ReleaseBlock[] {
  if (!rawBody || !rawBody.trim()) return [];

  const rawLines = rawBody.replace(/\r\n?/g, "\n").split("\n");

  // 跳过开头的空行
  let startIndex = 0;
  while (startIndex < rawLines.length && !rawLines[startIndex].trim()) {
    startIndex += 1;
  }

  // 若首行是冗余的「## 更新内容」标题，直接剔除
  if (startIndex < rawLines.length && REDUNDANT_TOP_HEADING_RE.test(rawLines[startIndex].trim())) {
    startIndex += 1;
  }

  const lines = rawLines.slice(startIndex);
  const blocks: ReleaseBlock[] = [];
  let i = 0;

  while (i < lines.length) {
    const trimmed = lines[i].trim();

    if (!trimmed) {
      i += 1;
      continue;
    }

    // 分割线
    if (/^(-{3,}|\*{3,}|_{3,})$/.test(trimmed)) {
      blocks.push({ type: "hr" });
      i += 1;
      continue;
    }

    // 标题
    const headingMatch = trimmed.match(/^(#{1,4})\s+(.+)$/);
    if (headingMatch) {
      const level = headingMatch[1].length;
      const text = headingMatch[2].replace(/\s+#+\s*$/, "").trim();
      blocks.push({
        type: "heading",
        level,
        text,
        tone: detectHeadingTone(text),
      });
      i += 1;
      continue;
    }

    // 引用块
    if (trimmed.startsWith(">")) {
      const quoteLines: string[] = [];
      while (i < lines.length && lines[i].trim().startsWith(">")) {
        quoteLines.push(lines[i].trim().replace(/^>\s?/, ""));
        i += 1;
      }
      blocks.push({
        type: "quote",
        tokens: parseInlineTokens(quoteLines.join(" ").trim()),
      });
      continue;
    }

    // 列表块（支持嵌套缩进与缩进续行）
    const firstList = matchListLine(lines[i]);
    if (firstList) {
      const entries: RawListLine[] = [firstList];
      const baseOrdered = firstList.ordered;
      i += 1;

      while (i < lines.length) {
        const curLine = lines[i];
        const curTrimmed = curLine.trim();

        // 允许列表项之间出现单个空行（常见于宽松 Markdown 写法），仅当下一行仍是列表项时继续
        if (!curTrimmed) {
          const nextNonEmpty = lines.slice(i + 1).find((l) => l.trim().length > 0);
          if (nextNonEmpty && matchListLine(nextNonEmpty)) {
            i += 1;
            continue;
          }
          break;
        }

        const matched = matchListLine(curLine);
        if (matched) {
          entries.push(matched);
          i += 1;
          continue;
        }

        // 缩进续行拼接到上一条列表项
        const curIndent = measureIndent(curLine);
        if (curIndent > entries[entries.length - 1].indent && !/^#{1,4}\s/.test(curTrimmed)) {
          entries[entries.length - 1].content += ` ${curTrimmed}`;
          i += 1;
          continue;
        }

        break;
      }

      blocks.push({
        type: "list",
        ordered: baseOrdered,
        items: buildListTree(entries),
      });
      continue;
    }

    // 普通段落：合并连续普通文本行
    const paraLines: string[] = [trimmed];
    i += 1;
    while (i < lines.length) {
      const nextTrimmed = lines[i].trim();
      if (
        !nextTrimmed ||
        /^#{1,4}\s+/.test(nextTrimmed) ||
        /^(-{3,}|\*{3,}|_{3,})$/.test(nextTrimmed) ||
        nextTrimmed.startsWith(">") ||
        matchListLine(lines[i]) !== null
      ) {
        break;
      }
      paraLines.push(nextTrimmed);
      i += 1;
    }

    blocks.push({
      type: "paragraph",
      tokens: parseInlineTokens(paraLines.join(" ")),
    });
  }

  return blocks;
}
