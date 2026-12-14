/**
 * `/install/beta`: the script of the beta channel, built into
 * `dist/install/beta.sh`. `public/_redirects` serves it at `/install/beta` as
 * well, and `public/_headers` gives it a text type.
 */
import type { APIRoute } from 'astro';
import { installPath, installScript } from '@/data/install';

export const prerender = true;

export const GET: APIRoute = ({ site }) =>
  new Response(installScript(new URL(installPath('beta'), site).href, 'beta'));
