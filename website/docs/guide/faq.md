# 常见问题排查

汇总使用云梭过程中最常遇到的问题与对应排查方法。

---

## 宝塔面板 API 相关

### Q：宝塔「测试连接」提示无法连接面板 / `error sending request`？
面板地址必须包含 **完整协议 + 端口 + 安全入口**，即你在浏览器里登录宝塔面板用的完整 URL（如 `https://1.2.3.4:1178/xxxxxxxx`）。只填 IP 会默认连到 443/80 端口而失败。

### Q：宝塔提示 TLS / 证书错误？
宝塔面板默认常使用自签名 HTTPS 证书。请编辑该服务器，勾选 **「允许自签名证书」** 后重新测试连接。

### Q：宝塔提示 IP 不在白名单？
宝塔报错信息里通常会直接附带你的当前公网 IP，将其复制到宝塔面板 **「设置 → API 接口 → IP 白名单」** 中保存即可。
注意：家庭宽带或移动网络的公网 IP 可能会定期变化，IP 变动后需要更新白名单。

### Q：宝塔部署提示「远程执行超时」？
通常是因为宝塔面板的计划任务服务未正常运行。排查步骤：
1. 登录宝塔面板进入 **「计划任务」** 页；
2. 手动新建一个简单 Shell 任务（脚本内容填 `echo hello`），点击「执行」再看「日志」，确认能正常输出；
3. 检查列表中是否有残留的 `yunsuo-*` 临时任务，如有请删除后重试。

---

## SSH 与服务器环境相关

### Q：SSH 部署提示 `unzip` 或 `curl` 不存在？
前端产物解压依赖 `unzip`，健康检查依赖 `curl`。请在目标 Linux 服务器上安装：
```bash
# CentOS / Rocky / AlmaLinux
yum install -y unzip curl

# Ubuntu / Debian
apt update && apt install -y unzip curl
```

### Q：本地 Java 项目识别不到 Maven？
云梭会自动依次探测系统 `PATH`、`MAVEN_HOME` 以及 IntelliJ IDEA 内置的 Maven。如果仍未探测到，请在项目配置中手动指定 `mvn` 绝对路径，或将 Maven 的 `bin` 目录加入系统环境变量。

### Q：切换 Git 分支后本地运行 Spring Boot 报 `ClassNotFoundException` 或 MyBatis 找不到旧 Mapper？
云梭内置了 **Maven 旧产物自动预防机制**，会在启动前自动清理残留的孤儿资源文件与跨分支旧 `target`。如果遇到异常，也可直接点击服务操作栏的 **「清理并重启」** 一键彻底清理 `target` 并重新编译。详见 [本地运行视图](/features/local-runner)。

---

## 安装与安全相关

### Q：macOS 提示“已损坏”或“无法验证开发者”？
这是因为开源版本未做 Apple 商业签名公证，属于 macOS Gatekeeper 的正常拦截。请任选以下方式放行：
- 在「应用程序」中**右键云梭 → 打开**，再点确认；
- 或在终端执行：`xattr -cr /Applications/云梭.app`。

### Q：服务器密码和私钥安全吗？会上传到云端吗？
**完全本地运行，不会上传任何数据。** 所有密码、私钥口令与宝塔 API 密钥均存入系统级凭据保险箱（Windows 凭据管理器 / macOS 钥匙串），SQLite 数据库不存储明文；导出的配置分享包（`.yunsuo.json`）也会自动剔除全部服务器凭据与敏感环境变量。
