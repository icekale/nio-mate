// 发布主页前运行：把正式版的安装包和版本信息放进 download/，连不上 GitHub 的人从这里查新版本和下载。
// 应用同时问这里和 GitHub，取较新的那个，所以发版后晚些发布主页也没关系。
// 只改发布用的那一份，不要在自己的工作目录里提交结果。用法：node scripts/mirror-release.mjs site
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const RELEASES = "https://api.github.com/repos/icekale/nio-mate/releases";
const PLACE = "https://niomate.net/download/";
/** 主页上的下载链接用不带版本的名字，见 install.html */
export const PACKAGES = ["arm64.dmg", "intel.dmg", "android.apk"];
/** 版本信息会被缓存，拿到旧信息的人要下载的还是旧文件，所以最近几版都留着 */
const KEEP = 3;

async function get(url) {
  const headers = url.startsWith(RELEASES) && process.env.GH_TOKEN ? { Authorization: `Bearer ${process.env.GH_TOKEN}` } : {};
  const response = await fetch(url, { headers });
  if (!response.ok) throw new Error(`${url} 返回 ${response.status}`);
  return Buffer.from(await response.arrayBuffer());
}

export async function mirror(site, read = get) {
  const json = async url => JSON.parse(await read(url));
  const latest = await json(`${RELEASES}/latest`);
  const earlier = (await json(`${RELEASES}?per_page=20`)).filter(release => !release.draft && !release.prerelease && release.tag_name !== latest.tag_name);
  const folder = join(site, "download");
  mkdirSync(folder, { recursive: true });
  const copy = async asset => {
    const file = await read(asset.browser_download_url);
    if (`sha256:${createHash("sha256").update(file).digest("hex")}` !== asset.digest) throw new Error(`${asset.name} 和 GitHub 上的校验值不同`);
    writeFileSync(join(folder, asset.name), file);
    return file;
  };
  const wanted = release => release.assets.filter(asset => PACKAGES.some(name => asset.name.endsWith(`-${name}`)));
  await Promise.all(earlier.slice(0, KEEP - 1).flatMap(wanted).map(copy));
  const assets = await Promise.all(PACKAGES.map(async name => {
    const asset = wanted(latest).find(asset => asset.name.endsWith(`-${name}`));
    if (!asset) throw new Error(`${latest.tag_name} 没有 ${name}`);
    writeFileSync(join(folder, `NIO-Mate-${name}`), await copy(asset));
    return { name: asset.name, size: asset.size, digest: asset.digest, browser_download_url: PLACE + asset.name };
  }));
  // 格式和 GitHub 的回答相同，应用用同一段代码读
  const { tag_name, published_at, body } = latest;
  writeFileSync(join(folder, "latest.json"), JSON.stringify({ tag_name, published_at, body, assets }));
  return tag_name;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) console.log(`download/ 里最新的是 ${await mirror(process.argv[2])}`);
