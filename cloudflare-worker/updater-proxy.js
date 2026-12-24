/**
 * 云梭（YunSuo）自动更新 Cloudflare Worker 加速代理
 *
 * 作用：
 * 1. 仅白名单代理 GitHub 仓库 rangang/yunsuo 的 Releases 资产，防止被盗刷为公共代理；
 * 2. 访问 /latest.json 时，自动将其中各平台的下载链接改写为当前加速域名（如 https://dl.ggbbx.cn/...），
 *    从而实现检查更新与安装包下载全链路国内加速；
 * 3. 安装包采用流式透传并保留 Content-Length，确保客户端可准确显示下载进度条。
 */

const GITHUB_OWNER = "rangang";
const GITHUB_REPO = "yunsuo";
const RELEASE_PREFIX = `https://github.com/${GITHUB_OWNER}/${GITHUB_REPO}/releases/`;
const CORS_HEADERS = {
  "access-control-allow-origin": "*",
  "access-control-allow-methods": "GET, HEAD, OPTIONS",
  "access-control-allow-headers": "Content-Type, Range",
};

export default {
  async fetch(request) {
    if (request.method === "OPTIONS") {
      return new Response(null, { status: 204, headers: CORS_HEADERS });
    }
    if (request.method !== "GET" && request.method !== "HEAD") {
      return new Response("Method Not Allowed", { status: 405 });
    }

    const reqUrl = new URL(request.url);
    const pathname = reqUrl.pathname;

    // 解码后拦截路径穿越（包括 %2e%2e），防止绕过白名单
    let decodedPath = pathname;
    try {
      decodedPath = decodeURIComponent(pathname);
    } catch {
      return new Response("Bad Request", { status: 400 });
    }
    if (pathname.includes("..") || decodedPath.includes("..")) {
      return new Response("Bad Request", { status: 400 });
    }

    // 1. 根目录健康检查
    if (pathname === "/" || pathname === "/health") {
      return new Response(
        JSON.stringify({
          service: "yunsuo-updater-proxy",
          repo: `${GITHUB_OWNER}/${GITHUB_REPO}`,
          endpoint: `${reqUrl.origin}/latest.json`,
        }),
        {
          headers: {
            "content-type": "application/json; charset=utf-8",
            "cache-control": "no-store",
            ...CORS_HEADERS,
          },
        }
      );
    }

    try {
      // 2. latest.json：拉取最新清单并将安装包下载链接改写为当前加速域名
      if (
        pathname === "/latest.json" ||
        pathname === "/releases/latest/download/latest.json"
      ) {
        const upstreamUrl = `${RELEASE_PREFIX}latest/download/latest.json`;
        const upstreamResp = await fetch(upstreamUrl, {
          method: "GET",
          redirect: "follow",
          signal: AbortSignal.timeout(10000),
          headers: {
            "user-agent": "YunSuo-Updater-Proxy/1.0",
            accept: "application/json",
          },
          cf: { cacheTtl: 180, cacheEverything: true },
        });

        if (!upstreamResp.ok) {
          return new Response(`Upstream error: ${upstreamResp.status}`, {
            status: upstreamResp.status,
            headers: CORS_HEADERS,
          });
        }

        let manifest;
        try {
          manifest = await upstreamResp.json();
        } catch {
          return new Response("Bad Gateway: invalid upstream JSON", {
            status: 502,
            headers: CORS_HEADERS,
          });
        }

        if (manifest && typeof manifest === "object" && manifest.platforms) {
          for (const key of Object.keys(manifest.platforms)) {
            const item = manifest.platforms[key];
            if (item && typeof item.url === "string" && item.url.startsWith(RELEASE_PREFIX)) {
              const relPath = item.url.slice(RELEASE_PREFIX.length);
              item.url = `${reqUrl.origin}/releases/${relPath}`;
            }
          }
        }

        return new Response(JSON.stringify(manifest, null, 2), {
          status: 200,
          headers: {
            "content-type": "application/json; charset=utf-8",
            "cache-control": "public, max-age=300",
            ...CORS_HEADERS,
          },
        });
      }

      // 3. Release 资产流式代理：仅放行 /releases/download/<tag>/<file> 与 /releases/latest/download/<file>
      const isTaggedReleasePath = /^\/releases\/download\/[^/]+\/[^/]+$/.test(pathname);
      const isLatestReleasePath = /^\/releases\/latest\/download\/[^/]+$/.test(pathname);

      if (!isTaggedReleasePath && !isLatestReleasePath) {
        return new Response("Not Found", { status: 404 });
      }

      const targetUrl = `https://github.com/${GITHUB_OWNER}/${GITHUB_REPO}${pathname}`;
      const proxyHeaders = new Headers({
        "user-agent": "YunSuo-Updater-Proxy/1.0",
      });
      const rangeHeader = request.headers.get("range");
      if (rangeHeader) {
        proxyHeaders.set("range", rangeHeader);
      }

      const upstreamResp = await fetch(targetUrl, {
        method: request.method,
        redirect: "follow",
        signal: AbortSignal.timeout(30000),
        headers: proxyHeaders,
      });

      if (!upstreamResp.ok && upstreamResp.status !== 206) {
        return new Response(`Upstream error: ${upstreamResp.status}`, {
          status: upstreamResp.status,
          headers: CORS_HEADERS,
        });
      }

      const respHeaders = new Headers();
      for (const h of [
        "content-type",
        "content-length",
        "content-range",
        "accept-ranges",
        "content-disposition",
        "etag",
        "last-modified",
      ]) {
        const v = upstreamResp.headers.get(h);
        if (v) respHeaders.set(h, v);
      }
      // 固定 tag 资产不可变可长缓存；latest 浮动路径仅短缓存 5 分钟，避免发版后下到旧安装包
      respHeaders.set(
        "cache-control",
        isTaggedReleasePath ? "public, max-age=86400, immutable" : "public, max-age=300"
      );
      respHeaders.set("access-control-allow-origin", "*");

      return new Response(upstreamResp.body, {
        status: upstreamResp.status,
        headers: respHeaders,
      });
    } catch (err) {
      const msg = err && err.name === "TimeoutError" ? "Gateway Timeout" : "Bad Gateway";
      const code = err && err.name === "TimeoutError" ? 504 : 502;
      return new Response(msg, { status: code, headers: CORS_HEADERS });
    }
  },
};
