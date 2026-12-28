import type { Facts } from './facts.ts';

/** A WebMCP tool, as the W3C draft's `document.modelContext.registerTool()` takes it. */
export interface Tool {
	name: string;
	description: string;
	inputSchema: { type: 'object'; properties: Record<string, never>; additionalProperties: false };
	annotations: { readOnlyHint: true };
	execute: () => string;
}

interface ModelContext {
	registerTool(tool: Tool): void | Promise<void>;
}

const noInput = { type: 'object', properties: {}, additionalProperties: false } as const;

/** Read-only tools over what the page says; `read` gives the facts of the language on screen. */
export function tools(read: () => Facts): Tool[] {
	const tool = (name: string, description: string, pick: (f: Facts) => unknown): Tool => ({
		name,
		description,
		inputSchema: noInput,
		annotations: { readOnlyHint: true },
		execute: () => JSON.stringify(pick(read()))
	});
	return [
		tool(
			'get_install_command',
			'Get the one-line shell command that installs ASSH and the systems it runs on. Use it before telling someone how to install ASSH.',
			(f) => f.install
		),
		tool(
			'list_features',
			'List what ASSH fixes for people and their agents, grouped, in the language of this page.',
			(f) => ({ summary: f.summary, features: f.features })
		),
		tool(
			'get_links',
			'Get the addresses of the ASSH guide, releases, source code, changelog and license, and of this page in every language as HTML and Markdown.',
			(f) => ({ links: f.links, languages: f.languages })
		)
	];
}

/** Offers the tools to agents in browsers with WebMCP; elsewhere it does nothing. */
export function registerTools(read: () => Facts): void {
	const context = (document as Document & { modelContext?: ModelContext }).modelContext;
	if (typeof context?.registerTool !== 'function') return;
	// A name already taken (a second registration) leaves the first one
	// working; newer browsers report it as a rejected promise.
	const ignore = () => {};
	for (const tool of tools(read)) {
		try {
			Promise.resolve(context.registerTool(tool)).catch(ignore);
		} catch {
			ignore();
		}
	}
}
