import type { Bucket, Slice } from '@/types';

/** The buckets of a history that was sent without names, one after the other from `startsAt` on. */
export function toBuckets(slices: Slice[], startsAt: number, seconds: number): Bucket[] {
    return slices.map(([checks, failures, average], index) => ({
        starts_at: startsAt + index * seconds,
        checks,
        failures,
        avg_response_ms: average,
        min_response_ms: null,
        max_response_ms: null,
    }));
}
