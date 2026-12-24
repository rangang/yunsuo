/**
 * 面向 VitePress Local Search（MiniSearch）的轻量中文分词器
 * 将英文/数字按词元切分，将连续中文按单字 + 双字（bigram）混合切分，显著提升中文关键词命中率
 */
export function tokenizeZh(text: string): string[] {
  if (!text) return []
  const normalized = text.toLowerCase()
  const tokens: string[] = []

  // 提取英文单词、数字与常见标识符（如 mcp, sftp, yunsuo-cli）
  const asciiMatches = normalized.match(/[a-z0-9][a-z0-9._-]*/g)
  if (asciiMatches) {
    tokens.push(...asciiMatches)
  }

  // 提取连续汉字序列，生成单字与双字组合以兼顾短词与长句检索
  const cjkRuns = normalized.match(/[\u4e00-\u9fa5]+/g)
  if (cjkRuns) {
    for (const run of cjkRuns) {
      for (let i = 0; i < run.length; i++) {
        tokens.push(run[i])
        if (i + 1 < run.length) {
          tokens.push(run.slice(i, i + 2))
        }
      }
    }
  }

  return Array.from(new Set(tokens))
}
