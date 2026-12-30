// 用长期签名密钥打安卓安装包，生成 release/NIO-Mate-<版本>-android.apk。
// 密钥只在维护者的电脑上，见 apps/android/README.md。
import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

// 证书指纹。安卓只允许同一把密钥签名的新版覆盖旧版，用错密钥时在这里停下，不会发出去。
const CERTIFICATE = "2cbab4ec84a215ebedcbaad0474ca7e6430c0ab390e1d0522fe19091f3d26d83";

const root = fileURLToPath(new URL("..", import.meta.url));
const project = join(root, "apps/android");
const { version } = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
const signing = process.env.NIO_ANDROID_SIGNING ?? join(homedir(), ".nio-mate-signing/android.properties");
const sdk = process.env.ANDROID_HOME ?? join(homedir(), "Library/Android/sdk");
if (!existsSync(signing)) stop(`没有找到签名密钥：${signing}`);

const built = join(project, "build/outputs/apk/release/nio-mate-android-release.apk");
// 配置缓存会把密码存进 .gradle，打正式包时不用它
execFileSync("./gradlew", ["clean", "assembleRelease", "--no-configuration-cache"], { cwd: project, stdio: "inherit", env: { ...process.env, ANDROID_HOME: sdk, NIO_ANDROID_SIGNING: signing } });

const tools = join(sdk, "build-tools", readdirSync(join(sdk, "build-tools")).sort((a, b) => a.localeCompare(b, "en", { numeric: true })).at(-1));
const read = (tool, ...args) => execFileSync(join(tools, tool), args, { encoding: "utf8" });
const signers = new Set([...read("apksigner", "verify", "--print-certs", built).matchAll(/certificate SHA-256 digest: (\w+)/g)].map(([, digest]) => digest));
if ([...signers].join() !== CERTIFICATE) stop(`签名不是发布密钥：${[...signers].join() || "没有签名"}`);
const [, name, code, shown] = /package: name='([^']+)' versionCode='(\d+)' versionName='([^']+)'/.exec(read("aapt2", "dump", "badging", built));
if (name !== "io.github.icekale.niomate" || shown !== version) stop(`安装包不对：${name} ${shown}`);
if (execFileSync("unzip", ["-p", built], { maxBuffer: 256 * 1024 * 1024 }).includes(homedir())) stop("安装包里有本机路径");

const out = join(root, "release", `NIO-Mate-${version}-android.apk`);
mkdirSync(join(root, "release"), { recursive: true });
copyFileSync(built, out);
console.log(`${out}\n版本 ${shown}（${code}），签名已核对`);

function stop(message) {
  console.error(message);
  process.exit(1);
}
