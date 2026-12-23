import { mount } from "svelte";
import App from "./App.svelte";
import { stampPlatform } from "./platform";

stampPlatform();
mount(App, { target: document.getElementById("app")! });
