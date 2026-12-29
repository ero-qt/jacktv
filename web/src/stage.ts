export type Stage = 'awaiting_code' | 'awaiting_owner';

export async function loadStage(): Promise<Stage> {
  const response = await fetch('/api/state');
  if (!response.ok) {
    throw new Error(`/api/state returned ${response.status}`);
  }

  const state: { stage: Stage } = await response.json();
  return state.stage;
}
