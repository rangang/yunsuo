# 简介与安装

**云梭（YunSuo）** 是一款面向开发者与「AI Agent 开发完顺手部署」场景的轻量级桌面 CI/CD 工具。配置一次后，每次发版只需点一个按钮（或交给 AI Agent 通过 MCP 调用），即可自动完成：

<div class="ys-flow-pills">
  <span>1. 本地构建</span><em>→</em>
  <span>2. 产物打包</span><em>→</em>
  <span>3. 上传（SFTP / 宝塔 API）</span><em>→</em>
  <span>4. 远程备份</span><em>→</em>
  <span>5. 原子替换</span><em>→</em>
  <span>6. 重启</span><em>→</em>
  <span>7. 健康检查</span>
</div>

部署失败时支持**一键原子回滚**，全程无需搭建笨重的 CI 服务器，也无需把服务器密码写进脚本或代码仓库。

## 系统要求

### 本机环境
- **Windows**：Windows 10 / 11（x64）。系统一般自带 WebView2 运行时；若缺失，安装向导会自动引导下载。
- **macOS**：macOS 10.15 及以上（Intel / Apple Silicon 通用安装包）。

### 目标服务器要求
- Linux 服务器，以下两种接入方式任选其一：
  - **SSH 模式**：可正常 SSH 登录即可；
  - **宝塔面板 API 模式**：服务器已安装宝塔面板，**无需开放 SSH 端口**。
- 前端项目原子解压需要服务器具备 `unzip`；健康检查需要 `curl`（绝大多数 Linux 发行版默认已安装）。

---

## 下载与安装

前往 [下载页](/download) 选择「国内加速下载」或「GitHub Releases」获取最新安装包。

### Windows 安装
1. 下载 `YunSuo_*_x64-setup.exe`（NSIS 简体中文安装界面）。
2. 双击运行并按向导完成安装，安装完成后即可在开始菜单或桌面启动云梭。

### macOS 安装
1. 下载 `YunSuo_*_universal.dmg`，双击挂载镜像后将 **「云梭」** 拖入 **「应用程序（Applications）」**。
2. 由于当前开源版本未购买 Apple 开发者公证签名，首次打开会被系统安全策略拦截，请任选以下一种方式放行：
   - **图形界面放行**：在「应用程序」文件夹中**右键点击云梭 → 打开**，在确认弹窗中再次点击「打开」；
   - **终端命令放行**：
     ```bash
     xattr -cr /Applications/云梭.app
     ```

::: tip 应用内自动更新
云梭自 `v0.3.1` 起内置签名校验自动更新，默认优先走国内加速通道检测新版本，无需每次手动重装。详情见 [配置分享与自动更新](/features/config-sharing)。
:::

---

## 下一步

安装完成后，按以下三步即可在 10 分钟内跑通第一次部署：

1. [添加服务器（SSH / 宝塔 API）](/guide/server-setup)
2. [新建项目与一键部署](/guide/project-and-deploy)
3. [一键回滚与历史设置](/guide/rollback-and-history)
