import { invokeNative } from "./nativeBridge";
import type { AppEntry, AppState, LaunchResult, ProxyCheck, ProxyProfile } from "./models";

export interface ProcessObservation {
  environmentStatus: "matches" | "notApplicable" | "unverified";
  observedConnections: { pid: number; remote: string; classification: "configuredProxy" | "otherLoopback" | "possibleBypass" | "unknown" }[];
  inspectedPids: number[];
  suspectedBypass: boolean;
  coverageLimited: boolean;
}
export const api = {
  loadState: () => invokeNative<AppState>("load_state"),
  saveProfile: (profile: ProxyProfile) => invokeNative<AppState>("save_profile", { profile }),
  deleteProfile: (id: string) => invokeNative<AppState>("delete_profile", { id }),
  saveApp: (entry: AppEntry) => invokeNative<AppState>("save_app", { entry }),
  deleteApp: (id: string) => invokeNative<AppState>("delete_app", { id }),
  testProxy: (profile: ProxyProfile) => invokeNative<ProxyCheck>("test_proxy", { profile }),
  probeEgress: (profile: ProxyProfile) => invokeNative<{ ip: string; country: string }>("probe_egress", { profile }),
  observeProcess: (id: string) => invokeNative<ProcessObservation>("observe_process", { id }),
  launchApp: (id: string) => invokeNative<LaunchResult>("launch_app", { id }),
};

export function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
