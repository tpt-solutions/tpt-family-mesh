// SPDX-License-Identifier: MIT OR Apache-2.0
import { mount } from 'svelte';
import App from './App.svelte';

const app = mount(App, { target: document.getElementById('app')! });

export default app;
