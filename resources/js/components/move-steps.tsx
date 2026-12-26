import { Check, LoaderCircle, X } from 'lucide-react';
import type { ReactNode } from 'react';

import { cn } from '@/lib/utils';

export type StepState = 'done' | 'current' | 'pending' | 'failed';

export interface MoveStep {
    key: string;
    title: string;
    /** What is happening or what happened, under the title. */
    detail?: ReactNode;
    state: StepState;
}

/** The steps of a move from top to bottom, so it is plain what is done, what runs now and what is left. */
export function MoveSteps({ steps }: { steps: MoveStep[] }) {
    return (
        <ol className="grid">
            {steps.map((step, index) => (
                <li key={step.key} className="grid grid-cols-[1.5rem_minmax(0,1fr)] gap-x-3">
                    <div className="flex flex-col items-center">
                        <Marker state={step.state} number={index + 1} />
                        {index < steps.length - 1 && (
                            <span
                                aria-hidden
                                className={cn('my-1 w-px flex-1 bg-border', step.state === 'done' && 'bg-status-up/50')}
                            />
                        )}
                    </div>
                    <div className={cn('pb-5', index === steps.length - 1 && 'pb-0')}>
                        <p
                            aria-current={step.state === 'current' ? 'step' : undefined}
                            className={cn(
                                'text-sm leading-6 font-medium',
                                step.state === 'pending' && 'text-muted-foreground',
                            )}
                        >
                            {step.title}
                        </p>
                        {step.detail && <div className="mt-0.5 text-sm text-muted-foreground">{step.detail}</div>}
                    </div>
                </li>
            ))}
        </ol>
    );
}

function Marker({ state, number }: { state: StepState; number: number }) {
    const base = 'flex size-6 shrink-0 items-center justify-center rounded-full text-xs font-medium';

    switch (state) {
        case 'done':
            return (
                <span className={cn(base, 'bg-status-up/15 text-status-up')}>
                    <Check className="size-3.5" aria-hidden />
                </span>
            );
        case 'current':
            return (
                <span className={cn(base, 'bg-brand-soft text-brand')}>
                    <LoaderCircle className="size-3.5 animate-spin motion-reduce:animate-none" aria-hidden />
                </span>
            );
        case 'failed':
            return (
                <span className={cn(base, 'bg-status-down/15 text-status-down')}>
                    <X className="size-3.5" aria-hidden />
                </span>
            );
        default:
            return <span className={cn(base, 'border text-muted-foreground')}>{number}</span>;
    }
}
