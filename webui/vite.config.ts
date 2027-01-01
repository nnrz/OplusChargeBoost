import { fileURLToPath, URL } from 'node:url';
import react from '@vitejs/plugin-react';
import { defineConfig, type Plugin } from 'vitest/config';

function postProcessHtml(html: string): string {
  let out = html.replace(/<script\b[^>]*>/g, (openTag) => {
    if (openTag.endsWith('</script>')) return openTag;
    if (/\bsrc=/.test(openTag)) return '<script defer src="./assets/app.js">';
    return openTag.replace(/\s+crossorigin(="[^"]*")?/g, '').replace(/\s+type="module"/g, '');
  });
  out = out.replace(/<script\b[^>]*type="module"[^>]*><\/script>/g, '<script defer src="./assets/app.js"></script>');
  out = out.replace(/<link\b[^>]*>/g, (linkTag) => {
    if (/rel="stylesheet"/.test(linkTag) || /\.css/.test(linkTag)) return '<link rel="stylesheet" href="./assets/style.css">';
    return linkTag.replace(/\s+crossorigin(="[^"]*")?/g, '');
  });
  if (!out.includes('src="./assets/app.js"')) {
    out = out.replace('</head>', '  <script defer src="./assets/app.js"></script>\n  </head>');
  }
  if (!out.includes('href="./assets/style.css"')) {
    out = out.replace('</head>', '  <link rel="stylesheet" href="./assets/style.css">\n  </head>');
  }
  return out;
}

function classicIifeHtml(): Plugin {
  return {
    name: 'opluschargeboost-classic-iife-html',
    enforce: 'post',
    transformIndexHtml: {
      order: 'post',
      handler(html) { return postProcessHtml(html); },
    },
    generateBundle(_options, bundle) {
      const htmlAsset = bundle['index.html'];
      if (htmlAsset && htmlAsset.type === 'asset') {
        htmlAsset.source = postProcessHtml(String(htmlAsset.source));
      }
    },
  };
}

export default defineConfig({
  base: './',
  plugins: [react(), classicIifeHtml()],
  resolve: { alias: { '@': fileURLToPath(new URL('./src', import.meta.url)) } },
  build: {
    outDir: '../dist/opluschargeboost/webroot',
    emptyOutDir: true,
    assetsDir: 'assets',
    sourcemap: false,
    target: 'es2020',
    cssCodeSplit: false,
    modulePreload: false,
    rollupOptions: {
      output: {
        format: 'iife',
        inlineDynamicImports: true,
        entryFileNames: 'assets/app.js',
        assetFileNames: (assetInfo) =>
          assetInfo.name && assetInfo.name.endsWith('.css') ? 'assets/style.css' : 'assets/[name][extname]',
      },
    },
  },
  test: {
    environment: 'jsdom',
    setupFiles: ['./src/test/setup.ts'],
    globals: true,
    css: true,
    testTimeout: 15000,
  },
});
