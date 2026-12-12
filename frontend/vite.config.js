import { defineConfig } from "vite";
import tailwindcss from "@tailwindcss/vite";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
const pdfRoot = dirname(
  fileURLToPath(import.meta.resolve("pdfjs-dist/package.json")),
);
export default defineConfig({
  plugins: [
    tailwindcss(),
    {
      name: "pdf-viewer-assets",
      generateBundle() {
        for (const folder of ["cmaps", "standard_fonts", "wasm", "iccs"]) {
          for (const name of readdirSync(join(pdfRoot, folder))) {
            this.emitFile({
              type: "asset",
              fileName: "pdf-assets/" + folder + "/" + name,
              source: readFileSync(join(pdfRoot, folder, name)),
            });
          }
        }
      },
    },
  ],
});
