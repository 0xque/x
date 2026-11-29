# X landing (React + TypeScript)

This replaces the standalone JavaScript UI with typed React components while keeping the existing page copy, original CSS, images, image geometry, typography, screenshots, navigation, and dark/light theme key (`x-theme`) unchanged. The separate Hex website at `site/` is unrelated.

## Develop

Requires Node 22+.

```sh
cd landing
npm install
npm run dev
npm run check      # strict TypeScript check + Vite production build
npm run preview
```

## Deploy to x.0xque.com

Vite outputs static files to `landing/dist/`. In your hosting provider's build configuration, use root directory `landing`, build command `npm install && npm run build`, and output directory `dist` (Node 22+). Keep both configured hostnames attached. The canonical landing URL is [x.0xque.com](https://x.0xque.com/). `vercel.json` stages a temporary redirect from the exact legacy hostname, `x.querencia.art`, without affecting the new hostname or preview URLs. The `public/img/` tree mirrors the original image assets so existing relative `img/` paths still work.

**Important:** If your host currently publishes `landing/` directly without a build step, update its build settings *before* deploying this branch. Browsers cannot run TSX from `index.html` unbuilt. This repository has no workflow that deploys X's landing automatically; the workflows in `site/` publish the unrelated Hex site.

Check on mobile and desktop before rollout: both themes, hero screenshot tabs and morph animation, install tabs and copy button, carousel, FAQs, navigation, animations and reduced-motion setting. The visual stylesheet was not touched.

When a deployment is approved, first verify the canonical homepage and its entry assets. Verify the legacy homepage and an existing asset path return a single 307 to the same path and query on the canonical host. For example, check `/assets/<actual-entry>.js?x=a%2Fb` without following the redirect. Verify the new hostname does not redirect back. To roll back, deploy the previous landing build or remove this redirect rule. The site’s theme preference is local to each browser origin.
