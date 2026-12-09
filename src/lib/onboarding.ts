export const ONBOARDING_KEY = "coding-tools.onboarding.v1";
export type OnboardingState = "new" | "deferred" | "completed";

export function parseOnboardingState(raw: string | null): OnboardingState {
  return raw === "deferred" || raw === "completed" ? raw : "new";
}

export function shouldShowWelcome(state: OnboardingState, workspaceCount: number, loaded: boolean): boolean {
  return loaded && workspaceCount === 0 && state === "new";
}

export function readOnboardingState(): OnboardingState {
  try { return parseOnboardingState(localStorage.getItem(ONBOARDING_KEY)); } catch { return "new"; }
}

export function persistOnboardingState(state: OnboardingState) {
  try { localStorage.setItem(ONBOARDING_KEY, state); } catch { /* storage unavailable */ }
}
