import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { defineConfig, type HeadConfig } from 'vitepress'
import viteCompression from 'vite-plugin-compression'
import { generateSidebarItems } from './utils/autoSidebar'
import { tokenizeZh } from './utils/zhTokenizer'

const SITE_URL = 'https://rangang.github.io/yunsuo'
const SITE_TITLE = '云梭 YunSuo'
const SITE_DESC =
  '面向开发者与 AI Agent 的轻量级一键打包部署桌面工具：构建 → 打包 → SFTP/宝塔上传 → 备份 → 原子替换 → 重启 → 健康检查，失败一键回滚。'

const currentDir = path.dirname(fileURLToPath(import.meta.url))
const docsRoot = path.resolve(currentDir, '..')

const guideSidebar = generateSidebarItems({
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

const featuresSidebar = generateSidebarItems({
  docsRoot,
  dirName: 'features',
  preferredOrder: [
    'local-runner',
    'cli-and-mcp',
    'package-and-export',
    'monitor-and-logs',
    'config-sharing'
  ]
})

const sharedSidebar = [
  { text: '快速上手', collapsed: false, items: guideSidebar },
  { text: '进阶能力', collapsed: false, items: featuresSidebar }
]

export default defineConfig({
  base: '/yunsuo/',
  lang: 'zh-CN',
  title: SITE_TITLE,
  description: SITE_DESC,
  cleanUrls: true,
  lastUpdated: true,

  // 自动生成 sitemap.xml（构建产物根目录）
  sitemap: {
    hostname: `${SITE_URL}/`
  },

  head: [
    ['link', { rel: 'icon', type: 'image/svg+xml', href: '/yunsuo/logo.svg' }],
    ['link', { rel: 'preconnect', href: 'https://dl.ggbbx.cn', crossorigin: '' }],
    ['meta', { name: 'theme-color', content: '#0ea5e9' }],
    ['meta', { name: 'author', content: '云梭 YunSuo' }],
    ['meta', { property: 'og:site_name', content: SITE_TITLE }],
    ['meta', { property: 'og:type', content: 'website' }],
    ['meta', { property: 'og:locale', content: 'zh_CN' }],
    ['meta', { name: 'twitter:card', content: 'summary_large_image' }]
  ],

  // 按页面动态注入规范化 canonical 与社交分享卡片（Open Graph / Twitter）
  transformHead({ pageData }) {
    const heads: HeadConfig[] = []
    const relativePath = pageData.relativePath
      .replace(/(^|\/)index\.md$/, '$1')
      .replace(/\.md$/, '')
    const canonicalUrl = relativePath ? `${SITE_URL}/${relativePath}` : `${SITE_URL}/`
    const pageTitle = pageData.title ? `${pageData.title} | ${SITE_TITLE}` : SITE_TITLE
    const pageDesc = pageData.description || SITE_DESC

    heads.push(['link', { rel: 'canonical', href: canonicalUrl }])
    heads.push(['meta', { property: 'og:url', content: canonicalUrl }])
    heads.push(['meta', { property: 'og:title', content: pageTitle }])
    heads.push(['meta', { property: 'og:description', content: pageDesc }])
    heads.push(['meta', { name: 'twitter:title', content: pageTitle }])
    heads.push(['meta', { name: 'twitter:description', content: pageDesc }])
    return heads
  },

  markdown: {
    image: {
      // 为所有 Markdown 图片开启原生懒加载
      lazyLoading: true
    },
    lineNumbers: true,
    container: {
      tipLabel: '提示',
      warningLabel: '注意',
      dangerLabel: '危险',
      infoLabel: '说明',
      detailsLabel: '展开详情'
    }
  },

  vite: {
    // 隔离父目录桌面端的 postcss/tailwind 配置，避免跨目录干扰
    css: {
      postcss: {
        plugins: []
      }
    },
    plugins: [
      // 生产构建同时生成 Gzip 与 Brotli 预压缩产物，大幅降低静态资源传输体积
      viteCompression({
        algorithm: 'gzip',
        ext: '.gz',
        threshold: 10240,
        deleteOriginFile: false
      }),
      viteCompression({
        algorithm: 'brotliCompress',
        ext: '.br',
        threshold: 10240,
        deleteOriginFile: false
      })
    ],
    build: {
      chunkSizeWarningLimit: 800,
      rollupOptions: {
        output: {
          // 客户端构建精细拆包，提升浏览器长效缓存命中率（自动避开 SSR 外部模块）
          manualChunks(id) {
            if (!id.includes('node_modules')) return undefined
            if (id.includes('lucide-vue-next')) return 'vendor-icons'
            if (id.includes('medium-zoom')) return 'vendor-zoom'
            return undefined
          }
        }
      }
    }
  },

  themeConfig: {
    logo: '/logo.svg',
    siteTitle: SITE_TITLE,

    nav: [
      { text: '首页', link: '/' },
      { text: '使用指南', link: '/guide/getting-started', activeMatch: '^/guide/' },
      { text: '进阶功能', link: '/features/local-runner', activeMatch: '^/features/' },
      { text: '下载', link: '/download' },
      { text: '更新日志', link: '/changelog' }
    ],

    sidebar: {
      '/guide/': sharedSidebar,
      '/features/': sharedSidebar
    },

    socialLinks: [{ icon: 'github', link: 'https://github.com/rangang/yunsuo' }],

    editLink: {
      pattern: 'https://github.com/rangang/yunsuo/edit/main/website/docs/:path',
      text: '在 GitHub 上编辑此页'
    },

    search: {
      provider: 'local',
      options: {
        miniSearch: {
          options: {
            // 接入中英文混合分词器，支持中文单字与双字词组检索
            tokenize: tokenizeZh
          },
          searchOptions: {
            fuzzy: 0.2,
            prefix: true,
            boost: { title: 4, text: 2, titles: 1 }
          }
        },
        translations: {
          button: {
            buttonText: '搜索文档',
            buttonAriaLabel: '搜索文档'
          },
          modal: {
            noResultsText: '未找到相关内容',
            resetButtonTitle: '清除查询条件',
            footer: {
              selectText: '选择',
              navigateText: '切换',
              closeText: '关闭'
            }
          }
        }
      }
    },

    outline: {
      level: [2, 3],
      label: '本页目录'
    },

    docFooter: {
      prev: '上一篇',
      next: '下一篇'
    },

    lastUpdated: {
      text: '最后更新于',
      formatOptions: {
        dateStyle: 'short',
        timeStyle: 'short'
      }
    },

    returnToTopLabel: '回到顶部',
    sidebarMenuLabel: '目录',
    darkModeSwitchLabel: '主题切换',
    lightModeSwitchTitle: '切换到浅色模式',
    darkModeSwitchTitle: '切换到深色模式',

    footer: {
      message: '基于 MIT 协议开源 · 面向开发者与 AI Agent 的轻量级桌面 CI/CD',
      copyright: 'Copyright © 2026 云梭 YunSuo'
    }
  }
})
