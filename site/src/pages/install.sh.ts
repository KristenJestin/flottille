/**
 * `/install`: the script of the default channel (`defaultChannel`), built into
 * `dist/install.sh`. `public/_redirects` serves it at `/install` as well, and
 * `public/_headers` gives it a text type.
 */
import type { APIRoute } from 'astro';
import { defaultChannel, installPath, installScript } from '@/data/install';

export const prerender = true;

export const GET: APIRoute = ({ site }) =>
  new Response(installScript(new URL(installPath(), site).href, defaultChannel));
