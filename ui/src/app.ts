import './styles/app.css';
import { mount } from 'svelte';
import App from './App.svelte';
import { startRouter } from './lib/router.svelte';

export function start(target: HTMLElement) {
  startRouter();
  return mount(App, { target });
}
