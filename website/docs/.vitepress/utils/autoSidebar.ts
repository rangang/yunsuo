import fs from 'node:fs'
import path from 'node:path'

export interface SidebarItem {
  text: string
  link: string
}

export interface AutoSidebarOptions {
  /** 文档根目录（如 website/docs） */
  docsRoot: string
  /** 子目录名（如 guide、features） */
  dirName: string
  /** 可选默认排序文件名列表（不含 .md 后缀），未列出的新文档按字母序自动追加到末尾 */
  preferredOrder?: string[]
}

interface ParsedDocMeta {
  slug: string
  title: string
  order: number | null
  hidden: boolean
}

/**
 * 解析 Markdown frontmatter 与一级标题，用于自动生成侧边栏项
 */
export function parseMarkdownMeta(content: string, fallbackSlug: string): Omit<ParsedDocMeta, 'slug'> {
  let title = ''
  let order: number | null = null
  let hidden = false

  // 解析 YAML frontmatter（仅提取 title / order / hidden 轻量字段，无额外依赖）
  const fmMatch = content.match(/^---\r?\n([\s\S]*?)\r?\n---/)
  if (fmMatch) {
    const fmBody = fmMatch[1]
    const titleMatch = fmBody.match(/^title:\s*['"]?(.+?)['"]?\s*$/m)
    if (titleMatch) {
      title = titleMatch[1].trim()
    }
    const orderMatch = fmBody.match(/^order:\s*(-?\d+)\s*$/m)
    if (orderMatch) {
      order = Number.parseInt(orderMatch[1], 10)
    }
    const hiddenMatch = fmBody.match(/^hidden:\s*(true|false)\s*$/m)
    if (hiddenMatch) {
      hidden = hiddenMatch[1] === 'true'
    }
  }

  // 若 frontmatter 未指定 title，回退提取第一个 H1 标题
  if (!title) {
    const body = fmMatch ? content.slice(fmMatch[0].length) : content
    const h1Match = body.match(/^#\s+(.+)$/m)
    if (h1Match) {
      title = h1Match[1].trim()
    }
  }

  return {
    title: title || fallbackSlug,
    order,
    hidden
  }
}

/**
 * 扫描指定文档目录，自动生成有序的 VitePress 侧边栏路由列表
 * 排序优先级：frontmatter order > preferredOrder 索引 > 文件名字母序
 */
export function generateSidebarItems(options: AutoSidebarOptions): SidebarItem[] {
  const targetDir = path.join(options.docsRoot, options.dirName)
  if (!fs.existsSync(targetDir)) {
    return []
  }

  const preferredOrder = options.preferredOrder ?? []
  const entries = fs.readdirSync(targetDir, { withFileTypes: true })

  const docs: ParsedDocMeta[] = []
  for (const entry of entries) {
    if (!entry.isFile() || !entry.name.endsWith('.md')) continue
    if (entry.name.toLowerCase() === 'index.md') continue

    const slug = entry.name.replace(/\.md$/, '')
    const fullPath = path.join(targetDir, entry.name)
    const content = fs.readFileSync(fullPath, 'utf-8')
    const meta = parseMarkdownMeta(content, slug)

    if (meta.hidden) continue
    docs.push({ slug, ...meta })
  }

  docs.sort((a, b) => {
    if (a.order !== null && b.order !== null && a.order !== b.order) {
      return a.order - b.order
    }
    if (a.order !== null && b.order === null) return -1
    if (a.order === null && b.order !== null) return 1

    const idxA = preferredOrder.indexOf(a.slug)
    const idxB = preferredOrder.indexOf(b.slug)
    if (idxA !== -1 && idxB !== -1) return idxA - idxB
    if (idxA !== -1) return -1
    if (idxB !== -1) return 1

    return a.slug.localeCompare(b.slug, 'en')
  })

  return docs.map((doc) => ({
    text: doc.title,
    link: `/${options.dirName}/${doc.slug}`
  }))
}
