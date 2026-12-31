import { useEffect, useRef, useState, type ReactNode } from 'react';

import { cn } from '@/lib/utils';

/** Rows drawn and dropped together. */
const CHUNK = 25;
/** Up to this many rows everything is drawn, so the browser's own search finds every row. */
const DRAW_ALL_UP_TO = 100;
/** How far outside the screen rows are already drawn, so scrolling at a normal pace never meets a gap. */
const MARGIN = '800px 0px';

interface Props<T> {
    items: T[];
    /** Draws one item as an element with the role `listitem`, with a key. */
    children: (item: T) => ReactNode;
    /** What a row is expected to measure in pixels, until it has been drawn once. */
    rowHeight: number;
    /** The rows of all lists on the page together, when this list is one of several. */
    total?: number;
    /** Leaves out the first rows until the browser finds them on screen. For every list on a page but the first. */
    startsBelow?: boolean;
    id?: string;
    hidden?: boolean;
    className?: string;
    /** Lays out the rows, such as `divide-y`. */
    rowsClassName?: string;
}

/** A list that only draws the rows near the screen. The page around it still holds, filters and selects every item. */
export function WindowedList<T>({
    items,
    children,
    rowHeight,
    total = items.length,
    startsBelow = false,
    id,
    hidden,
    className,
    rowsClassName,
}: Props<T>) {
    if (total <= DRAW_ALL_UP_TO) {
        return (
            <div role="list" id={id} hidden={hidden} className={cn(rowsClassName, className)}>
                {items.map(children)}
            </div>
        );
    }

    const chunks = Array.from({ length: Math.ceil(items.length / CHUNK) }, (_, index) =>
        items.slice(index * CHUNK, (index + 1) * CHUNK),
    );

    return (
        <div role="list" id={id} hidden={hidden} className={cn(rowsClassName, className)}>
            {chunks.map((chunk, index) => (
                <Chunk
                    key={index}
                    count={chunk.length}
                    rowHeight={rowHeight}
                    startsDrawn={index === 0 && !startsBelow}
                    className={rowsClassName}
                >
                    {() => chunk.map(children)}
                </Chunk>
            ))}
        </div>
    );
}

function Chunk({
    count,
    rowHeight,
    startsDrawn,
    className,
    children,
}: {
    count: number;
    rowHeight: number;
    startsDrawn: boolean;
    className?: string;
    children: () => ReactNode;
}) {
    const element = useRef<HTMLDivElement>(null);
    const [isNear, setIsNear] = useState(startsDrawn);
    // Kept per row, as a filter can change how many rows the chunk has while it is not drawn.
    const [measured, setMeasured] = useState(rowHeight);
    const rows = useRef(count);

    useEffect(() => {
        rows.current = count;
    }, [count]);

    useEffect(() => {
        const observer = new IntersectionObserver(
            (entries) => {
                const { isIntersecting, boundingClientRect } = entries[entries.length - 1];

                // A folded list measures nothing, which says nothing about its rows.
                if (!isIntersecting && boundingClientRect.height > 0) {
                    setMeasured(boundingClientRect.height / rows.current);
                }

                setIsNear(isIntersecting);
            },
            // The second margin does for a list that scrolls by itself what the first does for the page.
            { rootMargin: MARGIN, scrollMargin: MARGIN } as IntersectionObserverInit,
        );
        observer.observe(element.current!);

        return () => observer.disconnect();
    }, []);

    return (
        <div ref={element} className={className} style={isNear ? undefined : { height: measured * count }}>
            {isNear && children()}
        </div>
    );
}
