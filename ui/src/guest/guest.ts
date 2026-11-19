import { mount } from 'svelte';
import Guest from './Guest.svelte';

export function start(target: HTMLElement) {
  const token = decodeURIComponent(location.pathname.split('/')[2] || '');
  return mount(Guest, { target, props: { token } });
}
