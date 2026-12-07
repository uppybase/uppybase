import { Tooltip as TooltipPrimitive } from 'radix-ui';
import type { ComponentProps, ReactNode } from 'react';

import { cn } from '@/lib/utils';

function TooltipContent({ className, sideOffset = 6, ...props }: ComponentProps<typeof TooltipPrimitive.Content>) {
    return (
        <TooltipPrimitive.Portal>
            <TooltipPrimitive.Content
                data-slot="tooltip-content"
                sideOffset={sideOffset}
                className={cn(
                    'z-50 max-w-64 rounded-md border bg-popover px-2.5 py-1.5 text-xs text-popover-foreground shadow-md data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=delayed-open]:animate-in data-[state=delayed-open]:fade-in-0',
                    className,
                )}
                {...props}
            />
        </TooltipPrimitive.Portal>
    );
}

/** A hint on hover and keyboard focus. Without `content` the child renders alone. */
function Tooltip({
    content,
    side,
    children,
}: {
    content: ReactNode;
    side?: ComponentProps<typeof TooltipPrimitive.Content>['side'];
    children: ReactNode;
}) {
    if (!content) {
        return children;
    }

    return (
        <TooltipPrimitive.Provider delayDuration={300}>
            <TooltipPrimitive.Root>
                <TooltipPrimitive.Trigger asChild>{children}</TooltipPrimitive.Trigger>
                <TooltipContent side={side}>{content}</TooltipContent>
            </TooltipPrimitive.Root>
        </TooltipPrimitive.Provider>
    );
}

export { Tooltip };
