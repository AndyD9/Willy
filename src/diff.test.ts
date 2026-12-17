import { expect, it } from "vitest";
import { numbered, parseDiff } from "./diff";

const DIFF = `diff --git a/src/a.ts b/src/a.ts
--- a/src/a.ts
+++ b/src/a.ts
@@ -10,3 +10,4 @@ function f() {
 même
-avant
+après
+ajouté
 fin
\\ No newline at end of file
diff --git a/b.txt b/b.txt
new file mode 100644
--- /dev/null
+++ b/b.txt
@@ -0,0 +1 @@
+seule
`;

it("une ligne qui commence par « -- » ou « ++ » n'est pas un en-tête", () => {
  const [file, ...others] = parseDiff("diff --git a/a.sql b/a.sql\nold mode 100644\nnew mode 100755\n--- a/a.sql\n+++ b/a.sql\n@@ -1 +1 @@\n--- vieux\n+++ b/autre");
  expect([file.path, others]).toEqual(["a.sql", []]);
  expect(numbered(file.lines).map((l) => l.sign + l.text)).toEqual(["@devient exécutable", "@", "--- vieux", "+++ b/autre"]);
});

it("numérote chaque ligne dans le fichier où elle se trouve", () => {
  const [first, second] = parseDiff(DIFF);
  expect([first.path, second.path]).toEqual(["src/a.ts", "b.txt"]);
  expect(numbered(first.lines).map((l) => [l.n, l.sign, l.text])).toEqual([
    [null, "@", "function f() {"],
    [10, " ", "même"],
    [11, "-", "avant"],
    [11, "+", "après"],
    [12, "+", "ajouté"],
    [13, " ", "fin"],
  ]);
  expect(numbered(second.lines)).toEqual([
    { n: null, sign: "@", text: "" },
    { n: 1, sign: "+", text: "seule" },
  ]);
});
