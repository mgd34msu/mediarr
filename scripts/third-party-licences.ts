// Writes the notices a built Mediarr has to be passed on with: the licence texts of the Rust
// crates linked into the program for the given targets, of the packages in the web interface,
// and of the data that ships inside it. Run by the build scripts and the Dockerfile; it needs
// cargo and web/node_modules (bun install).
//
//   bun scripts/third-party-licences.ts --target x86_64-unknown-linux-gnu --out FILE
//
// --target can be given more than once. Texts are read from the packages as they were built,
// so the list cannot fall behind Cargo.lock and bun.lock.
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, realpathSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");

const targets: string[] = [];
let out = "";
const args = process.argv.slice(2);
for (let i = 0; i < args.length; i += 2) {
  if (args[i] === "--target" && args[i + 1]) targets.push(args[i + 1]);
  else if (args[i] === "--out" && args[i + 1]) out = args[i + 1];
  else fail(`unknown or incomplete option ${args[i]}`);
}
if (targets.length === 0 || !out) fail("give --target TRIPLE (once or more) and --out FILE");

function fail(message: string): never {
  console.error(`third-party-licences: ${message}`);
  process.exit(1);
}

interface Package {
  name: string;
  version: string;
  licence: string;
  authors: string[];
  texts: string[];
}

const LICENCE_NAME = /^(licen[cs]es?|copying|copyright|notice|unlicense)([-._].*)?$/i;
// Source files that happen to carry such a name.
const NOT_A_LICENCE = /\.(rs|c|h|sh|py|toml|json)$/i;
// The compression libraries a crate bundles ship the GPL too: for their command-line tools,
// which are not built, or as the other choice beside the BSD licence that is taken here.
const THE_GPL = /^\s*GNU (LESSER )?(LIBRARY )?GENERAL PUBLIC LICENSE/;
const NOT_BUILT = /^(tests?|testdata|fuzz|benches|examples?|node_modules)$/i;

/** The licence files of a package folder; `depth` reaches the sources a crate bundles. */
function licenceFiles(folder: string, depth: number): string[] {
  const found: string[] = [];
  for (const entry of readdirSync(folder).sort()) {
    const path = join(folder, entry);
    const named = LICENCE_NAME.test(entry) && !NOT_A_LICENCE.test(entry);
    if (statSync(path).isDirectory()) {
      if (NOT_BUILT.test(entry)) continue;
      if (named) found.push(...readdirSync(path).sort().map((file) => join(path, file)));
      else if (depth > 0) found.push(...licenceFiles(path, depth - 1));
    } else if (named) {
      found.push(path);
    }
  }
  return found;
}

const read = (path: string) => readFileSync(path, "utf8").replace(/\r\n/g, "\n").trimEnd();

// ----- Rust crates ------------------------------------------------------------------------------

interface CargoPackage {
  id: string;
  name: string;
  version: string;
  source: string | null;
  license: string | null;
  license_file: string | null;
  authors: string[];
  manifest_path: string;
  links: string | null;
  targets: { kind: string[] }[];
}

interface Metadata {
  packages: CargoPackage[];
  resolve: { nodes: { id: string; deps: { pkg: string; dep_kinds: { kind: string | null }[] }[] }[] };
}

/** The crates linked into the program: what the server depends on to run, not to be built. */
function crates(): Package[] {
  const found = new Map<string, Package>();
  for (const target of targets) {
    const metadata: Metadata = JSON.parse(
      execFileSync(
        process.env.CARGO || "cargo",
        ["metadata", "--format-version", "1", "--locked", "--filter-platform", target],
        { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 },
      ),
    );
    const packages = new Map(metadata.packages.map((p) => [p.id, p]));
    const nodes = new Map(metadata.resolve.nodes.map((n) => [n.id, n]));
    const program = metadata.packages.find((p) => p.name === "mediarr-server" && !p.source);
    if (!program) fail("cargo metadata does not name mediarr-server");
    const seen = new Set<string>();
    const waiting = [program.id];
    while (waiting.length > 0) {
      const id = waiting.pop()!;
      const p = packages.get(id)!;
      // A procedural macro runs in the compiler; neither it nor what it uses is linked.
      if (seen.has(id) || p.targets.some((t) => t.kind.includes("proc-macro"))) continue;
      seen.add(id);
      for (const dep of nodes.get(id)!.deps) {
        if (dep.dep_kinds.some((k) => k.kind === null)) waiting.push(dep.pkg);
      }
      if (!p.source) continue;
      const folder = dirname(p.manifest_path);
      const files = licenceFiles(folder, p.links ? 3 : 0);
      if (p.license_file) files.push(join(folder, p.license_file));
      found.set(`${p.name} ${p.version}`, {
        name: p.name,
        version: p.version,
        licence: p.license ?? "see the licence text",
        authors: p.authors,
        texts: [...new Set(files.map((file) => resolve(file)))]
          .filter(existsSync)
          .map(read)
          .filter((text) => !THE_GPL.test(text) || /^L?GPL-[^ ]+$/.test(p.license ?? "")),
      });
    }
  }
  return [...found.values()];
}

// ----- Web packages -----------------------------------------------------------------------------

/** Where a package is installed, looked up from a folder as Node does it. */
function installed(name: string, from: string): string {
  for (let folder = from; ; folder = dirname(folder)) {
    const manifest = join(folder, "node_modules", name, "package.json");
    if (existsSync(manifest)) return dirname(realpathSync(manifest));
    if (folder === dirname(folder)) fail(`${name} is not installed: run "bun install" in web/`);
  }
}

/** The packages whose code is in the built interface. */
function webPackages(): Package[] {
  const web = join(root, "web");
  const dependencies = (folder: string): string[] =>
    Object.keys(JSON.parse(readFileSync(join(folder, "package.json"), "utf8")).dependencies ?? {});
  // Tailwind's base styles and Vite's loading code end up in the bundle too, without the rest
  // of what these two build tools depend on.
  const waiting = [...dependencies(web), "tailwindcss", "vite"].map((name) => ({ name, from: web }));
  const found = new Map<string, Package>();
  while (waiting.length > 0) {
    const { name, from } = waiting.pop()!;
    const folder = installed(name, from);
    const manifest = JSON.parse(readFileSync(join(folder, "package.json"), "utf8"));
    const key = `${name} ${manifest.version}`;
    if (found.has(key)) continue;
    let texts = licenceFiles(folder, 0).map(read);
    // Vite's file goes on with the licences of what Vite itself is made of.
    if (name === "vite") texts = texts.map((text) => text.split("# Licenses of bundled dependencies")[0].trimEnd());
    found.set(key, {
      name,
      version: manifest.version,
      licence: manifest.license ?? "see the licence text",
      authors: [manifest.author?.name ?? manifest.author].filter((a) => typeof a === "string"),
      texts,
    });
    if (name !== "vite" && name !== "tailwindcss") {
      waiting.push(...dependencies(folder).map((dep) => ({ name: dep, from: folder })));
    }
  }
  return [...found.values()];
}

// ----- Texts ------------------------------------------------------------------------------------

const MIT = `Permission is hereby granted, free of charge, to any person obtaining a copy of this
software and associated documentation files (the "Software"), to deal in the Software without
restriction, including without limitation the rights to use, copy, modify, merge, publish,
distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the
Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or
substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING
BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.`;

const BSD_3 = `Redistribution and use in source and binary forms, with or without modification, are
permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this list of
   conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright notice, this list of
   conditions and the following disclaimer in the documentation and/or other materials provided
   with the distribution.
3. Neither the name of the copyright holder nor the names of its contributors may be used to
   endorse or promote products derived from this software without specific prior written
   permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR
IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND
FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR
CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR
OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE
POSSIBILITY OF SUCH DAMAGE.`;

const rust = crates().sort((a, b) => `${a.name} ${a.version}`.localeCompare(`${b.name} ${b.version}`, "en"));
const web = webPackages().sort((a, b) => a.name.localeCompare(b.name, "en"));

/** A full text one of the packages ships, for those that name the licence and ship none. */
function shipped(marks: string[]): string {
  const text = rust.flatMap((p) => p.texts).find((t) => marks.every((mark) => t.includes(mark)));
  return text ?? fail(`no package ships the text of the licence with "${marks[0]}"`);
}
const apache = () => shipped(["Version 2.0, January 2004", "END OF TERMS AND CONDITIONS"]);
const mpl = () => shipped(["Mozilla Public License Version 2.0", "Exhibit B"]);

// Linked from the toolchain, so cargo lists neither.
rust.push({ name: "Rust standard library", version: "", licence: "MIT OR Apache-2.0", authors: [], texts: [apache()] });
if (targets.some((target) => target.endsWith("-musl"))) {
  const notice = `Copyright (c) 2005-2020 Rich Felker, et al.\n\n${MIT}`;
  rust.push({ name: "musl libc", version: "", licence: "MIT", authors: [], texts: [notice] });
}

/** What to give for a package that ships no licence file, from the licence it names. */
function standIn(p: Package): string {
  const holders = p.authors.join(", ") || `the authors of ${p.name}`;
  if (!p.licence.includes(" AND ")) {
    if (p.licence.includes("Apache-2.0")) return apache();
    if (/\bMIT\b/.test(p.licence)) return `Copyright (c) ${holders}\n\n${MIT}`;
    if (p.licence.includes("BSD-3-Clause")) return `Copyright (c) ${holders}\n\n${BSD_3}`;
    if (p.licence.includes("MPL-2.0")) return mpl();
  }
  return fail(`${p.name} ${p.version} (${p.licence}) ships no licence file and none is known for it`);
}

// One copy of each text, with everything it covers; spacing is all that sets many of them apart.
const texts = new Map<string, { text: string; covers: string[] }>();
for (const p of [...rust, ...web]) {
  for (const text of p.texts.length > 0 ? p.texts : [standIn(p)]) {
    const key = text.replace(/\s+/g, " ").trim();
    const entry = texts.get(key) ?? { text, covers: [] };
    const label = `${p.name} ${p.version}`.trim();
    if (!entry.covers.includes(label)) entry.covers.push(label);
    texts.set(key, entry);
  }
}

const heading = (title: string, mark: string) => `${title}\n${mark.repeat(title.length)}\n`;
const listed = (packages: Package[]) =>
  packages
    .map((p) => {
      const by = p.authors.length > 0 ? `, by ${p.authors.join(", ")}` : "";
      return `${`${p.name} ${p.version}`.trim()} (${p.licence})${by}`;
    })
    .join("\n");
const data = [
  "crates/mediarr-indexers/definitions/NOTICE",
  "crates/mediarr-trash/guide/NOTICE",
  "packaging/licences/seerr-NOTICE",
].map((file) => read(join(root, file)));

writeFileSync(
  out,
  [
    heading("Third-party software and data in Mediarr", "="),
    `Mediarr is under the GNU General Public License, version 3 or later; see the file LICENSE.
This file names what others wrote that is part of the program, built for ${targets.join(" and ")}.
The source of each Rust crate is at https://crates.io/crates/NAME/VERSION and of each web
package at https://www.npmjs.com/package/NAME/v/VERSION.
`,
    heading("Rust crates", "-"),
    `${listed(rust)}\n`,
    heading("Packages in the web interface", "-"),
    `${listed(web)}\n`,
    heading("Data", "-"),
    `Translations from Sonarr, Radarr, Lidarr, Prowlarr and Bazarr, and Bazarr's lists of OCR
corrections, are under the GNU General Public License, version 3 (the file LICENSE).
`,
    `${data.join("\n\n")}\n`,
    heading("Licence texts", "-"),
    ...[...texts.values()].map(({ text, covers }) => `=== Covers: ${covers.join(", ")} ===\n\n${text}\n`),
  ].join("\n"),
);
console.log(`third-party-licences: ${rust.length} crates and ${web.length} web packages in ${out}`);
