import { describe, it } from 'node:test'
import assert from 'node:assert/strict'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseMarkdownMeta, generateSidebarItems } from './autoSidebar.ts'
import { tokenizeZh } from './zhTokenizer.ts'

const currentDir = path.dirname(fileURLToPath(import.meta.url))
const docsRoot = path.resolve(currentDir, '../..')

describe('autoSidebar 自动侧边栏生成器', () => {
  it('parseMarkdownMeta 应优先读取 frontmatter 并回退到 H1 标题', () => {
    const withFm = `---\ntitle: 自定义标题\norder: 2\n---\n# 忽略的标题`
    assert.deepEqual(parseMarkdownMeta(withFm, 'demo'), {
      title: '自定义标题',
      order: 2,
      hidden: false
    })

    const onlyH1 = `# 简介与安装\n\n正文内容`
    assert.deepEqual(parseMarkdownMeta(onlyH1, 'getting-started'), {
      title: '简介与安装',
      order: null,
      hidden: false
    })
  })

  it('generateSidebarItems 应自动扫描 guide 目录并按偏好顺序输出路由', () => {
    const items = generateSidebarItems({
      docsRoot,
      dirName: 'guide',
      preferredOrder: [
        'getting-started',
        'server-setup',
        'project-and-deploy',
        'rollback-and-history',
        'faq'
      ]
    })

    assert.equal(items.length, 5)
    assert.equal(items[0].link, '/guide/getting-started')
    assert.equal(items[0].text, '简介与安装')
    assert.equal(items[4].link, '/guide/faq')
  })
})

describe('zhTokenizer 中文分词器', () => {
  it('应同时切分中英文并生成中文双字词元', () => {
    const tokens = tokenizeZh('宝塔 API 白名单与 MCP 部署')
    assert.ok(tokens.includes('api'))
    assert.ok(tokens.includes('mcp'))
    assert.ok(tokens.includes('宝塔'))
    assert.ok(tokens.includes('白名'))
    assert.ok(tokens.includes('名单'))
    assert.ok(tokens.includes('部署'))
  })
})
