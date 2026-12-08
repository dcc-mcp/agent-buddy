// Mirror the runtime ESM facade: named exports plus the CommonJS API as default.
export * from "./index.cjs";
import * as api from "./index.cjs";
export default api;
