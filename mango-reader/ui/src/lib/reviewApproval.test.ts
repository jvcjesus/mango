import { afterEach, expect, it, vi } from 'vitest';
import { approveReviewQueueItem, batchApproveReviewQueue } from './api';

afterEach(() => vi.unstubAllGlobals());

it('sends camelCase review IDs and preserves mixed batch outcomes', async () => {
  const preview = { volumeNumber: 1, status: 'dry_run_preview', message: 'Simulation' };
  const batch = {
    totalRequested: 2, approvedCount: 0, failedCount: 1,
    results: [preview, { volumeNumber: 2, status: 'error', message: 'Blocked' }],
    message: 'One blocked',
  };
  const fetchMock = vi.fn().mockResolvedValueOnce(Response.json(preview))
    .mockResolvedValueOnce(Response.json(batch));
  vi.stubGlobal('fetch', fetchMock);
  expect((await approveReviewQueueItem(7)).status).toBe('dry_run_preview');
  expect(await batchApproveReviewQueue([7, 8])).toEqual(batch);
  expect(fetchMock).toHaveBeenLastCalledWith('api/monitoring/review-queue/batch-approve',
    expect.objectContaining({ method: 'POST', body: JSON.stringify({ itemIds: [7, 8] }) }));
});
