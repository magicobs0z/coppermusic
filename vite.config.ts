import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import vue from "@vitejs/plugin-vue";
import { defineConfig } from "vite";

const fromRoot = (path: string) => fileURLToPath(new URL(path, import.meta.url));
export default defineConfig(({ mode }) => {
  const native = mode === "native-sample";
  const { frontend } = JSON.parse(readFileSync(fromRoot(native ? "./examples/native/module.json" : "./module.json"), "utf8"));
  return {
    plugins: [vue()],
    clearScreen: false,
    server: { port: 1520, strictPort: true },
    build: {
      outDir: fromRoot(`./${frontend.dist}`),
      emptyOutDir: true,
      lib: {
        entry: fromRoot(native ? "./src/native/register.ts" : "./src/register.ts"),
        formats: ["es"],
        fileName: () => frontend.register,
        cssFileName: "module",
      },
      rolldownOptions: {
        // Keep the launcher's Vue and router singletons via the host import map.
        external: ["vue", "vue-router"],
        output: {
          assetFileNames: "assets/[name][extname]",
          chunkFileNames: "assets/[name]-[hash].js",
        },
      },
    },
  };
});
