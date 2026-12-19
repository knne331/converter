import { readFileSync } from 'node:fs';
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import { resolve } from 'node:path';

const packageVersion = JSON.parse(
  readFileSync(resolve(import.meta.dirname, 'package.json'), 'utf8'),
).version as string;

export default defineConfig({
  root: resolve(import.meta.dirname, 'src/renderer'),
  define: {
    __APP_VERSION__: JSON.stringify(packageVersion),
  },
  base: './',
  plugins: [react()],
  build: {
    outDir: resolve(import.meta.dirname, 'out/renderer'),
    emptyOutDir: true,
    target: 'chrome120',
  },
});
