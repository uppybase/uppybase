import { ChevronLeft, ChevronRight } from 'lucide-react';
import type { ComponentProps } from 'react';
import { DayPicker } from 'react-day-picker';

import { buttonVariants } from '@/components/ui/button';
import { cn } from '@/lib/utils';

/** A month to pick a day from. Weeks start on Monday, as in the schedules the app shows. */
function Calendar({ className, classNames, ...props }: ComponentProps<typeof DayPicker>) {
    return (
        <DayPicker
            showOutsideDays
            weekStartsOn={1}
            className={cn('w-fit', className)}
            classNames={{
                months: 'relative flex flex-col gap-4',
                month: 'flex flex-col gap-3',
                month_caption: 'flex h-8 items-center justify-center',
                caption_label: 'text-sm font-medium',
                nav: 'absolute inset-x-0 top-0 flex items-center justify-between',
                button_previous: cn(buttonVariants({ variant: 'ghost', size: 'icon' }), 'size-8 text-muted-foreground'),
                button_next: cn(buttonVariants({ variant: 'ghost', size: 'icon' }), 'size-8 text-muted-foreground'),
                month_grid: 'border-collapse',
                weekdays: 'flex',
                weekday: 'w-9 text-[0.8rem] font-normal text-subtle',
                week: 'mt-1 flex',
                day: 'size-9 p-0 text-center text-sm',
                day_button:
                    'inline-flex size-9 items-center justify-center rounded-md font-normal transition-colors outline-none hover:bg-accent focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none',
                selected:
                    '[&>button]:bg-primary [&>button]:text-primary-foreground [&>button]:hover:bg-primary [&>button]:hover:text-primary-foreground',
                today: '[&>button]:font-semibold [&>button]:text-brand',
                outside: 'text-subtle',
                disabled: 'text-muted-foreground opacity-40',
                hidden: 'invisible',
                ...classNames,
            }}
            components={{
                Chevron: ({ orientation }) =>
                    orientation === 'left' ? <ChevronLeft className="size-4" /> : <ChevronRight className="size-4" />,
            }}
            {...props}
        />
    );
}

export { Calendar };
