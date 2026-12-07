// Lancé par `npm version` (script « version »), après le changement de package.json et avant
// le commit : reporte la version dans Cargo.toml et Cargo.lock, et vérifie que les nouveautés
// de cette version sont écrites dans src/changelog.ts.
import { readFileSync, writeFileSync } from "node:fs";

const version = JSON.parse(readFileSync("package.json", "utf8")).version;

const changelog = readFileSync("src/changelog.ts", "utf8");
if (!changelog.includes(`version: "${version}"`)) {
  console.error(`\nAjoute d'abord les nouveautés de la ${version} dans src/changelog.ts, puis relance npm version.\n`);
  process.exit(1);
}

const toml = "src-tauri/Cargo.toml";
writeFileSync(toml, readFileSync(toml, "utf8").replace(/^version = ".*"$/m, `version = "${version}"`));

const lock = "src-tauri/Cargo.lock";
writeFileSync(
  lock,
  readFileSync(lock, "utf8").replace(/(\[\[package\]\]\nname = "willy"\nversion = )".*"/, `$1"${version}"`),
);
console.log(`Cargo.toml et Cargo.lock passés en ${version}.`);
