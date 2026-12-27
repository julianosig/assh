/** Names of the card illustrations; the dictionaries may only use these. */
export const motifs = [
	'terminal',
	'install',
	'cycle',
	'socket',
	'gauge',
	'tabs',
	'upload',
	'progress',
	'folder',
	'port',
	'image',
	'language',
	'vault',
	'lock',
	'cloud',
	'shield'
] as const;

export type Motif = (typeof motifs)[number];
