import { describe, it } from 'node:test'
import assert from 'node:assert/strict'
import {
  DEFAULT_VERSION,
  GITHUB_RELEASES_URL,
  parseVersionFromManifest,
  buildDownloadAssets,
  fetchLatestVersion
} from './releases.ts'

describe('releases 下载解析工具', () => {
  it('buildDownloadAssets 应生成符合 release.yml 命名的双平台与双通道下载链接', () => {
    const assets = buildDownloadAssets('0.3.3')

    assert.equal(assets.version, '0.3.3')
    assert.equal(assets.tag, 'v0.3.3')
    assert.equal(assets.releasesPageUrl, GITHUB_RELEASES_URL)

    assert.equal(assets.desktop.windows.fileName, 'YunSuo_0.3.3_x64-setup.exe')
    assert.equal(
      assets.desktop.windows.acceleratedUrl,
      'https://dl.ggbbx.cn/releases/download/v0.3.3/YunSuo_0.3.3_x64-setup.exe'
    )
    assert.equal(
      assets.desktop.windows.githubUrl,
      'https://github.com/rangang/yunsuo/releases/download/v0.3.3/YunSuo_0.3.3_x64-setup.exe'
    )

    assert.equal(assets.desktop.macos.fileName, 'YunSuo_0.3.3_universal.dmg')
    assert.equal(
      assets.desktop.macos.acceleratedUrl,
      'https://dl.ggbbx.cn/releases/download/v0.3.3/YunSuo_0.3.3_universal.dmg'
    )
    assert.equal(
      assets.desktop.macos.githubUrl,
      'https://github.com/rangang/yunsuo/releases/download/v0.3.3/YunSuo_0.3.3_universal.dmg'
    )

    assert.equal(assets.cli.windows.fileName, 'yunsuo-cli_0.3.3_x64.exe')
    assert.equal(assets.cli.macos.fileName, 'yunsuo-cli_0.3.3_macos-universal.tar.gz')
  })

  it('parseVersionFromManifest 应规范化版本号并拒绝非法数据', () => {
    assert.equal(parseVersionFromManifest({ version: 'v0.3.4' }), '0.3.4')
    assert.equal(parseVersionFromManifest({ version: '0.4.0' }), '0.4.0')
    assert.equal(parseVersionFromManifest({ version: '  v1.2.3-beta.1 ' }), '1.2.3-beta.1')
    assert.equal(parseVersionFromManifest({}), null)
    assert.equal(parseVersionFromManifest(null), null)
    assert.equal(parseVersionFromManifest({ version: 'not-a-version' }), null)
  })

  it('fetchLatestVersion 在网络异常时应静默降级至 DEFAULT_VERSION', async () => {
    const failingFetch = async () => {
      throw new Error('network error')
    }

    const result = await fetchLatestVersion(failingFetch, 50)
    assert.equal(result.version, DEFAULT_VERSION)
    assert.equal(result.isFallback, true)
  })

  it('fetchLatestVersion 在返回有效 manifest 时应返回实时版本', async () => {
    const okFetch = async () => ({
      ok: true,
      json: async () => ({ version: 'v0.3.5' })
    })

    const result = await fetchLatestVersion(okFetch, 200)
    assert.equal(result.version, '0.3.5')
    assert.equal(result.isFallback, false)
  })
})
