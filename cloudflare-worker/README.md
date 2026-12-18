# 云梭自动更新部署指南（Cloudflare Workers + GitHub Releases）

本目录提供用于国内加速 GitHub Releases 检查更新与安装包下载的 Cloudflare Worker 脚本。

## 一、配置 GitHub 仓库 Secrets（用于安装包自动签名）

Tauri 更新签名密钥对已生成在本机 `C:\Users\yijielu\.tauri\yunsuo.key`（公钥已写入 `src-tauri/tauri.conf.json`，**切勿将私钥提交到 Git 仓库**）。

1. 打开 GitHub 仓库：`Settings` → `Secrets and variables` → `Actions` → `New repository secret`
2. 新增 Secret：
   - **Name**：`TAURI_SIGNING_PRIVATE_KEY`
   - **Secret**：复制 `C:\Users\yijielu\.tauri\yunsuo.key` 的**完整文本内容**粘贴进去
3. （可选）如果以后为私钥设置了密码，再新增 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`；当前无密码无需添加。

> 建议把 `yunsuo.key` 私钥备份到密码管理器中，丢失后未来版本将无法对旧版客户端进行无缝自动更新。

## 二、部署 Cloudflare Worker 并绑定 `dl.ggbbx.cn`

1. 登录 [Cloudflare 控制台](https://dash.cloudflare.com/)，确保域名 `ggbbx.cn` 已托管在 Cloudflare DNS。
2. 左侧菜单进入 **Workers & Pages** → **Create** → **Create Worker**，命名为 `yunsuo-updater-proxy`，点击部署。
3. 点击 **Edit code**，将本目录下的 `updater-proxy.js` 内容完整粘贴并 **Deploy**。
4. 进入该 Worker 的 **Settings** → **Domains & Routes** → **Add** → **Custom Domain**：
   - 输入 `dl.ggbbx.cn`，点击确认（Cloudflare 会自动添加 DNS 解析并签发 HTTPS 证书，约 1 分钟生效）。

## 三、验证是否生效

发布下一个版本 tag（如 `git tag v0.3.1 && git push origin v0.3.1`）并等待 GitHub Actions 完成 Release 后，访问：

- 健康检查：`https://dl.ggbbx.cn/health`
- 更新清单：`https://dl.ggbbx.cn/latest.json`

若返回的 JSON 中各平台的 `url` 已自动改写为 `https://dl.ggbbx.cn/releases/download/...`，说明国内加速通道已完全就绪；即使未来加速域名临时不可用，客户端也会自动降级直连 GitHub Releases。
