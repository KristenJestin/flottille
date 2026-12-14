/**
 * `/install/stable`: the script of the stable channel, built into
 * `dist/install/stable.sh`. `public/_redirects` serves it at `/install/stable`
 * as well, and `public/_headers` gives it a text type.
 */
import type { APIRoute } from 'astro';
import { installPath, installScript } from '@/data/install';

export const prerender = true;

export const GET: APIRoute = ({ site }) =>
  new Response(installScript(new URL(installPath('stable'), site).href, 'stable'));
