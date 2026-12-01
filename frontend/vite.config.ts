import { defineConfig, loadEnv } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

export default defineConfig(({ mode }) => {
  const { PW_JUDGE_API_TARGET } = loadEnv(mode, process.cwd(), "PW_JUDGE_API_");

  return {
    plugins: [react(), tailwindcss()],
    build: {
      rollupOptions: {
        output: {
          manualChunks: {
            editor: [
              "@uiw/react-codemirror",
              "@codemirror/lang-cpp",
              "@codemirror/lang-python",
              "@codemirror/theme-one-dark",
              "@codemirror/view",
            ],
            markdown: [
              "react-markdown",
              "remark-gfm",
              "remark-math",
              "rehype-katex",
              "katex",
            ],
          },
        },
      },
    },
    server: {
      port: 5173,
      proxy: {
        "/api": {
          target: PW_JUDGE_API_TARGET || "http://127.0.0.1:3000",
          changeOrigin: true,
        },
      },
    },
  };
});
