/**
 * 云梭发布版本与双通道下载链接解析工具
 * 优先从国内加速通道获取最新版本号，异常或超时时静默降级至内置版本
 */

export const DEFAULT_VERSION = '0.5.1'
export const GITHUB_REPO_URL = 'https://github.com/rangang/yunsuo'
export const GITHUB_RELEASES_URL = `${GITHUB_REPO_URL}/releases/latest`
export const ACCELERATED_BASE_URL = 'https://dl.ggbbx.cn'
export const ACCELERATED_MANIFEST_URL = `${ACCELERATED_BASE_URL}/latest.json`
export const GITHUB_MANIFEST_URL = `${GITHUB_REPO_URL}/releases/latest/download/latest.json`

export interface DownloadAsset {
  fileName: string
  acceleratedUrl: string
  githubUrl: string
}

export interface DownloadAssetsBundle {
  version: string
  tag: string
  releasesPageUrl: string
  desktop: {
    windows: DownloadAsset
    macos: DownloadAsset
  }
  cli: {
    windows: DownloadAsset
    macos: DownloadAsset
  }
}

export interface LatestVersionResult {
  version: string
  isFallback: boolean
}

type FetchLike = (
  input: string,
  init?: { signal?: AbortSignal }
) => Promise<{ ok: boolean; json: () => Promise<unknown> }>

const SEMVER_PATTERN = /^v?(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?)$/

/**
 * 从自动更新清单对象中提取规范化的语义化版本号
 * @param manifest latest.json 解析结果
 * @returns 去除前缀 v 的版本号，非法输入返回 null
 */
export function parseVersionFromManifest(manifest: unknown): string | null {
  if (!manifest || typeof manifest !== 'object') {
    return null
  }
  const raw = (manifest as { version?: unknown }).version
  if (typeof raw !== 'string') {
    return null
  }
  const match = raw.trim().match(SEMVER_PATTERN)
  return match ? match[1] : null
}

/**
 * 构造指定版本的单文件双通道下载链接
 */
function createAsset(tag: string, fileName: string): DownloadAsset {
  return {
    fileName,
    acceleratedUrl: `${ACCELERATED_BASE_URL}/releases/download/${tag}/${fileName}`,
    githubUrl: `${GITHUB_REPO_URL}/releases/download/${tag}/${fileName}`
  }
}

/**
 * 根据版本号生成桌面端与 CLI 的双平台双通道下载包信息
 * 文件名模板与 .github/workflows/release.yml 保持一致
 * @param version 语义化版本号（如 0.3.3）
 */
export function buildDownloadAssets(version: string = DEFAULT_VERSION): DownloadAssetsBundle {
  const normalized = parseVersionFromManifest({ version }) ?? DEFAULT_VERSION
  const tag = `v${normalized}`

  return {
    version: normalized,
    tag,
    releasesPageUrl: GITHUB_RELEASES_URL,
    desktop: {
      windows: createAsset(tag, `YunSuo_${normalized}_x64-setup.exe`),
      macos: createAsset(tag, `YunSuo_${normalized}_universal.dmg`)
    },
    cli: {
      windows: createAsset(tag, `yunsuo-cli_${normalized}_x64.exe`),
      macos: createAsset(tag, `yunsuo-cli_${normalized}_macos-universal.tar.gz`)
    }
  }
}

/**
 * 从单个清单地址请求并解析版本号
 */
async function fetchVersionFromUrl(
  fetchImpl: FetchLike,
  url: string,
  timeoutMs: number
): Promise<string | null> {
  const controller = typeof AbortController !== 'undefined' ? new AbortController() : undefined
  const timer = controller ? setTimeout(() => controller.abort(), timeoutMs) : undefined
  try {
    const response = await fetchImpl(url, { signal: controller?.signal })
    if (!response.ok) return null
    const data = await response.json()
    return parseVersionFromManifest(data)
  } catch {
    return null
  } finally {
    if (timer) clearTimeout(timer)
  }
}

/**
 * 异步请求更新清单获取最新版本号：优先国内加速通道，失败时二跳回退至 GitHub 直连清单，仍失败则静默降级至 DEFAULT_VERSION
 * @param fetchImpl 可注入的 fetch 实现（便于测试）
 * @param timeoutMs 单次请求超时毫秒数，默认 3000ms
 */
export async function fetchLatestVersion(
  fetchImpl: FetchLike | undefined = typeof fetch === 'function' ? fetch : undefined,
  timeoutMs: number = 3000
): Promise<LatestVersionResult> {
  if (!fetchImpl) {
    return { version: DEFAULT_VERSION, isFallback: true }
  }

  for (const url of [ACCELERATED_MANIFEST_URL, GITHUB_MANIFEST_URL]) {
    const parsed = await fetchVersionFromUrl(fetchImpl, url, timeoutMs)
    if (parsed) {
      return { version: parsed, isFallback: false }
    }
  }
  return { version: DEFAULT_VERSION, isFallback: true }
}
