// SPDX-License-Identifier: Apache-2.0
// The APT channel a device should follow, derived from its OEM's rollout stage.
export type RolloutStage = 'canary' | 'stable' | 'oem';

export function channelFor(stage: RolloutStage, slug: string): string {
  if (stage === 'canary') return 'canary';
  if (stage === 'stable') return 'stable';
  return `oem-${slug}`;
}
