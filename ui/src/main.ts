import '@fontsource-variable/inter';
import './styles/tokens.css';
import './styles/app.css';
import { mount } from 'svelte';
import App from './App.svelte';
import { applyAccent, savedAccent } from './lib/accent';
import { startRouter } from './lib/router.svelte';

applyAccent(savedAccent());
startRouter();

const app = mount(App, { target: document.getElementById('app')! });

export default app;
