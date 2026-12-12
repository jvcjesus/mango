import { expect, it } from 'vitest';
import { toast } from './toast.svelte';

it('collapses duplicate notices while preserving independent actions', () => {
  toast.clear();
  const first = toast.info('Saved', { duration: 0 });
  expect(toast.info('Saved', { duration: 0 })).toBe(first);
  for (let n = 0; n < 2; n++) {
    toast.info('Saved', { duration: 0, action: { label: 'Undo', run: () => {} } });
  }
  expect(toast.toasts).toHaveLength(3);
  toast.clear();
});
