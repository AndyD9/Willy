// Lancé par `npm version` (script « version »), après le changement de package.json et avant
// le commit : fait des nouveautés en attente (UPCOMING, src/changelog.ts) l'entrée de la nouvelle
// version, et reporte la version dans Cargo.toml et Cargo.lock.
import { readFileSync, writeFileSync } from "node:fs";

const version = JSON.parse(readFileSync("package.json", "utf8")).version;

const file = "src/changelog.ts";
const changelog = readFileSync(file, "utf8");
if (!changelog.includes(`version: "${version}"`)) {
  const upcoming = /(export const UPCOMING: string\[\] = \[)\n?((?:  .*\n)*)(\];)/;
  const head = "export const CHANGELOG: { version: string; changes: string[] }[] = [\n";
  const lines = changelog.match(upcoming)?.[2] ?? "";
  if (!lines.trim() || !changelog.includes(head)) {
    console.error(`\nRien à publier : ajoute d'abord les nouveautés dans UPCOMING (${file}), puis relance npm version.\n`);
    process.exit(1);
  }
  const entry = `  {\n    version: "${version}",\n    changes: [\n${lines.replace(/^/gm, "    ").replace(/ +$/, "")}    ],\n  },\n`;
  writeFileSync(file, changelog.replace(upcoming, "$1$3").replace(head, head + entry));
  console.log(`Nouveautés en attente passées sous la ${version}.`);
}

const toml = "src-tauri/Cargo.toml";
writeFileSync(toml, readFileSync(toml, "utf8").replace(/^version = ".*"$/m, `version = "${version}"`));

const lock = "src-tauri/Cargo.lock";
writeFileSync(
  lock,
  readFileSync(lock, "utf8").replace(/(\[\[package\]\]\nname = "willy"\nversion = )".*"/, `$1"${version}"`),
);
console.log(`Cargo.toml et Cargo.lock passés en ${version}.`);
