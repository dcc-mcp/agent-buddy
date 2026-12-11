// Both Node entry points share one implementation (and one class identity).
import api from "./index.cjs";
export const {
  BuddyClient, BuddyRole, BuddyStatus, OravPhase, BuddyGesture, SEMANTIC_ACTIONS, DEFAULT_ENDPOINT,
  DEFAULT_QUERY_TIMEOUT_MS, DEFAULT_YIELD_TIMEOUT_MS, DEFAULT_YIELD_TTL_MS,
  ENV_DISABLE, ENV_ENDPOINT, PROTOCOL_VERSION, resolveEndpoint,
} = api;
export default api;
