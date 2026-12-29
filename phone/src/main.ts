// Android 11 can start with WebView 83. Vite lowers syntax, while
// Svelte's templates and the phone's stores also need these methods.
import "core-js/modules/es.string.replace-all.js";
import "core-js/modules/es.array.at.js";
import "core-js/modules/es.object.has-own.js";
import { mount } from "svelte";
import App from "./App.svelte";
import { followKeys, stampPlatform } from "./platform";

stampPlatform();
followKeys();
mount(App, { target: document.getElementById("app")! });
