import { useState } from 'react';

import { BucketSummary, bucketLength } from '@/components/bucket-summary';
import { cn } from '@/lib/utils';
import type { Bucket } from '@/types';

interface Props {
    buckets: Bucket[];
    label: string;
    className?: string;
    /** Pass both to link the bar to another chart; the bar then leaves the readout to that chart. */
    hovered?: number | null;
    onHover?: (index: number | null) => void;
    /** The first and last bucket pinned by clicking, and what a click on a bucket does. */
    selected?: [number, number] | null;
    onSelect?: (index: number) => void;
}

export function UptimeBar({ buckets, label, className, hovered: linked, onHover, selected = null, onSelect }: Props) {
    const [own, setOwn] = useState<number | null>(null);
    const isLinked = onHover !== undefined;
    const hovered = isLinked ? (linked ?? null) : own;
    const setHovered = onHover ?? setOwn;
    const firstChecked = buckets.findIndex((bucket) => bucket.checks > 0);
    // Buckets from before the first check are history the monitor never had, not a gap in it.
    const isBeforeHistory = (index: number) => firstChecked === -1 || index < firstChecked;

    return (
        <div className={cn('relative', className)} onPointerLeave={() => setHovered(null)}>
            <div role="img" aria-label={label} className="flex h-7 items-stretch gap-0.5">
                {buckets.map((bucket, index) => (
                    <span
                        key={bucket.starts_at}
                        onPointerEnter={() => setHovered(index)}
                        onClick={onSelect && (() => onSelect(index))}
                        className={cn(
                            'flex-1 rounded-[2px] transition-[opacity,transform] duration-150 motion-reduce:transition-none',
                            isBeforeHistory(index) ? 'bg-border/40' : color(bucket),
                            hovered !== null && hovered !== index && 'opacity-40',
                            hovered === index && 'scale-y-115',
                            onSelect && 'cursor-pointer',
                            selected !== null &&
                                index >= selected[0] &&
                                index <= selected[1] &&
                                'opacity-100 ring-2 ring-brand ring-offset-1 ring-offset-card',
                        )}
                    />
                ))}
            </div>

            {!isLinked && hovered !== null && buckets[hovered] && (
                <BucketSummary
                    bucket={buckets[hovered]}
                    lengthSeconds={bucketLength(buckets)}
                    position={(hovered + 0.5) / buckets.length}
                    className="bottom-full mb-2"
                />
            )}
        </div>
    );
}

function color(bucket: Bucket): string {
    if (bucket.checks === 0) {
        return 'bg-border';
    }

    if (bucket.failures === 0) {
        return 'bg-status-up';
    }

    // Mostly-failed buckets read as an outage; a few failed checks in a long bucket read as degraded.
    return bucket.failures * 2 >= bucket.checks ? 'bg-status-down' : 'bg-status-degraded';
}
