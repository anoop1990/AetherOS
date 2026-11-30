// SPDX-License-Identifier: Apache-2.0
export function nextStage(stage: string): 'stable' | 'oem' | null {
  if (stage === 'canary') return 'stable';
  if (stage === 'stable') return 'oem';
  return null;
}

export function stageLabel(stage: string): string {
  return stage === 'oem' ? 'OEM' : stage.charAt(0).toUpperCase() + stage.slice(1);
}
