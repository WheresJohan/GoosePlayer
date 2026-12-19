// Writes licenses/APP.txt: the licence of every Rust crate and web package that
// ends up in gooseplayer.exe. Run `npm ci` first, then `node scripts/licenses.mjs`,
// after every change of Cargo.lock or package-lock.json. Needs the network for the
// texts that a package does not carry itself, and the rustup component rust-src.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "vite";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const modules = join(root, "node_modules");
const raw = "https://raw.githubusercontent.com";

// These packages carry no licence file. The texts come from their repository, at
// the commit the package was published from, and must have the SHA-256 given here.
const webview2 = [`${raw}/wravery/webview2-rs/edc2caf886175ccaebe86078c9cfe1ae2a187328/LICENSE`, "0dcf41516e608bbcb6cdc5229feb7b86fe4a643b85e7df251133c93408fdac73"];
const missing = {
  "alloc-stdlib": [`${raw}/dropbox/rust-alloc-no-stdlib/0a81fd6928ea3b33c8cd484aa4575d50ffb98012/LICENSE`, "c0c56f26d9c051cac4d200c34c84e7ae9aaa853e01a982a1df08b09931e518ae"],
  "clipboard-win": [`${raw}/DoumanAsh/clipboard-win/a71229f8eab05000491982a0e6b4b3e66b3e0c6c/LICENSE`, "c9bff75738922193e67fa726fa225535870d2aa1059f91452c411736284ad566"],
  "webview2-com": webview2,
  "webview2-com-macros": webview2,
  "webview2-com-sys": webview2,
};

const run = (command, args, cwd, env = {}) =>
  execFileSync(command, args, { cwd, env: { ...process.env, ...env }, encoding: "utf8", maxBuffer: 1 << 28 });

/** The packages that `start` needs at run time on 64-bit Windows, without itself. */
function crates(cwd, start, env) {
  const args = ["metadata", "--locked", "--format-version", "1", "--filter-platform", "x86_64-pc-windows-msvc"];
  const meta = JSON.parse(run("cargo", args, cwd, env));
  const packages = new Map(meta.packages.map((item) => [item.id, item]));
  const nodes = new Map(meta.resolve.nodes.map((node) => [node.id, node]));
  const first = meta.packages.find((item) => item.name === start).id;
  const seen = new Set([first]);
  for (const id of seen) {
    for (const dep of nodes.get(id).deps) {
      if (dep.dep_kinds.some((kind) => kind.kind === null)) seen.add(dep.pkg);
    }
  }
  seen.delete(first);
  return [...seen].map((id) => packages.get(id)).map((item) => ({ ...item, dir: dirname(item.manifest_path) }));
}

/** The packages whose code is in the built page. Nothing is written to dist. */
async function webPackages() {
  const result = await build({ root, logLevel: "warn", build: { write: false } });
  const names = new Set();
  for (const file of result.output) {
    for (const [id, part] of Object.entries(file.modules ?? {})) {
      const name = /.*node_modules[\\/]((?:@[^\\/]+[\\/])?[^\\/]+)/.exec(id)?.[1];
      if (name && part.renderedLength > 0) names.add(name.replace("\\", "/"));
    }
  }
  return [...names].map((name) => {
    const dir = join(modules, name);
    return { ...JSON.parse(readFileSync(join(dir, "package.json"), "utf8")), dir };
  });
}

const clean = (text) => text.replace(/^﻿/, "").replace(/\r\n?/g, "\n").replace(/[ \t]+$/gm, "").replace(/^\n+|\n+$/g, "");

function licenceTexts(dir) {
  return readdirSync(dir, { recursive: true, withFileTypes: true })
    .filter((file) => file.isFile() && /^((un)?licen[cs]e|copying|copyright|notice|patents)/i.test(file.name) && !/\.rs$/.test(file.name))
    .map((file) => join(file.parentPath, file.name))
    .filter((file) => !/[\\/](tests|node_modules)[\\/]/.test(relative(dir, file)))
    .sort()
    .map((file) => clean(new TextDecoder("utf-8", { fatal: true }).decode(readFileSync(file))));
}

async function download([url, sha256]) {
  const answer = await fetch(url);
  const bytes = Buffer.from(await answer.arrayBuffer());
  const actual = createHash("sha256").update(bytes).digest("hex");
  if (!answer.ok || actual !== sha256) throw new Error(`${url}: status ${answer.status}, SHA-256 ${actual}`);
  return clean(bytes.toString("utf8"));
}

const texts = new Map();
const number = (text) => texts.get(text) ?? texts.set(text, texts.size + 1).get(text);
const byName = (a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : a.version < b.version ? -1 : 1);

async function lines(list, address) {
  const out = [];
  for (const item of list.sort(byName)) {
    // The dialog package has no text of its own; its crate is from the same repository.
    const twin = /^@tauri-apps\/(plugin-.*)/.exec(item.name)?.[1];
    const found = [...licenceTexts(item.dir), ...(twin ? licenceTexts(app.find((c) => c.name === `tauri-${twin}`).dir) : [])];
    if (missing[item.name]) found.push(await download(missing[item.name]));
    if (item.name === "selectors") found.push(mpl); // Its repository has no licence file; its source names this text.
    if (!found.length) throw new Error(`no licence text for ${item.name} ${item.version}`);
    const numbers = [...new Set(found.map(number))].join(", ");
    out.push(`${item.name} ${item.version} | ${item.license} | ${address(item)} | text ${numbers}`);
  }
  return out;
}

const mpl = clean(readFileSync(join(root, "licenses", "MPL-2.0.txt"), "utf8"));
const crateAddress = (item) => `https://crates.io/crates/${item.name}/${item.version}`;
const webAddress = (item) => `https://www.npmjs.com/package/${item.name}/v/${item.version}`;

const app = crates(join(root, "src-tauri"), "gooseplayer");
const web = await webPackages();
const rustc = run("rustc", ["-vV"], join(root, "src-tauri"));
const [release, commit] = ["release", "commit-hash"].map((key) => new RegExp(`^${key}: (.*)$`, "m").exec(rustc)[1].trim());
const library = join(run("rustc", ["--print", "sysroot"], join(root, "src-tauri")).trim(), "lib", "rustlib", "src", "rust", "library");
if (!existsSync(library)) throw new Error("run: rustup component add rust-src");
// The standard library's own manifest uses unstable keys, so cargo needs RUSTC_BOOTSTRAP to read it.
const std = crates(join(library, "std"), "std", { RUSTC_BOOTSTRAP: "1" });
const rustTexts = [
  await download([`${raw}/rust-lang/rust/${commit}/LICENSE-MIT`, "b71bd43a069ca0641a9ecfe585ca7b3c53b5cc1608f8b68321168698e28b5ea1"]),
  await download([`${raw}/rust-lang/rust/${commit}/LICENSE-APACHE`, "62c7a1e35f56406896d7aa7ca52d0cc0d272ac022b5d2796e7d6905db8a3636a"]),
  ...licenceTexts(std.find((item) => item.name === "compiler_builtins").dir),
];

const appLines = await lines(app, crateAddress);
const webLines = await lines(web, webAddress);
const stdLines = await lines(std.filter((item) => item.source), crateAddress);
const mplLines = [...app, ...web]
  .filter((item) => item.license === "MPL-2.0")
  .map((item) =>
    item.dir.startsWith(modules)
      ? `${item.name} ${item.version}: https://registry.npmjs.org/${item.name}/-/${item.name}-${item.version}.tgz`
      : `${item.name} ${item.version}: https://static.crates.io/crates/${item.name}/${item.name}-${item.version}.crate and ${item.repository}`,
  );

const rule = "=".repeat(78);
const page = `Licences of the Rust crates and web packages in gooseplayer.exe

Made by scripts/licenses.mjs from Cargo.lock and package-lock.json. Do not edit.
Each line gives name and version, licence, address and the number of the text below.
Identical texts are printed only once. Where a licence says "OR", any one of them
applies. The engine in the lib folder is not part of this list; see ENGINE.txt.

Source code under the Mozilla Public License 2.0
------------------------------------------------
GoosePlayer uses these packages unchanged. Their source code is here:

${mplLines.join("\n")}

Rust crates (${app.length})
${"-".repeat(18)}
${appLines.join("\n")}

Web packages (${web.length})
${"-".repeat(16)}
${webLines.join("\n")}

Rust standard library ${release}
${"-".repeat(30)}
Rust ${release} | MIT OR Apache-2.0 | https://github.com/rust-lang/rust/tree/${commit} | text ${[...new Set(rustTexts.map(number))].join(", ")}
${stdLines.join("\n")}

${[...texts].map(([text, n]) => `${rule}\nText ${n}\n${rule}\n\n${text}\n`).join("\n")}`;

if (page.includes(root) || /[A-Za-z]:[\\/]+Users[\\/]/i.test(page)) throw new Error("a path of this PC is in the output");
writeFileSync(join(root, "licenses", "APP.txt"), page);
console.log(`licenses/APP.txt: ${app.length} crates, ${web.length} web packages, ${texts.size} texts, ${page.length} characters`);
