import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { readdirSync, readFileSync } from "node:fs";
import { defineConfig } from "vite";

const backend = process.env.MEDIARR_DEV_BACKEND ?? "http://127.0.0.1:7979";

/** The share of the English catalogue each language has, counted when the interface is built. */
function translatedShares(): Record<string, number> {
  const folder = new URL("./src/i18n/", import.meta.url);
  const keys = (file: string) => Object.keys(JSON.parse(readFileSync(new URL(file, folder), "utf8")) as Record<string, string>);
  const english = new Set(keys("en.json"));
  return Object.fromEntries(readdirSync(folder).map((file) => [file.replace(/\.json$/, ""), keys(file).filter((key) => english.has(key)).length / english.size]));
}

export default defineConfig({
  plugins: [react(), tailwindcss()],
  define: { __TRANSLATED__: JSON.stringify(translatedShares()) },
  resolve: { alias: { "@": new URL("./src", import.meta.url).pathname } },
  server: { proxy: { "/api": { target: backend, ws: true } } },
  // Relative links, so that one build works under any URL base; the server rewrites the page.
  base: "./",
  // The whole folder is built into the program, where source maps would make up most of it.
  // MEDIARR_SOURCEMAPS=1 has them for looking into the built interface with a browser's tools.
  build: { outDir: "dist", sourcemap: process.env.MEDIARR_SOURCEMAPS === "1" },
});
