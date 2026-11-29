import { defineConfig } from "cf/config";

export default defineConfig({
  worker: {
    name: "wslplane",
    compatibilityDate: "2026-11-28",
    workersDev: true,
    observability: {
      enabled: true,
    },
    assets: {
      notFoundHandling: "single-page-application",
    },
  },
});
