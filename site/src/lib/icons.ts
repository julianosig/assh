import BookOpen from '@lucide/svelte/icons/book-open';
import Pause from '@lucide/svelte/icons/pause';
import Play from '@lucide/svelte/icons/play';
import Scale from '@lucide/svelte/icons/scale';
import Sparkles from '@lucide/svelte/icons/sparkles';
import Terminal from '@lucide/svelte/icons/terminal';
import UserX from '@lucide/svelte/icons/user-x';

/** Every icon the page draws, by the name the components and dictionaries use. */
export const icons = {
	book: BookOpen,
	license: Scale,
	features: Sparkles,
	terminal: Terminal,
	'no-root': UserX,
	pause: Pause,
	play: Play
};

export type IconName = keyof typeof icons;
