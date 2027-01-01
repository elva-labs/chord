const root = document.documentElement;
const btn = document.querySelector("button");

btn.onclick = () => {
  const dark = root.classList.toggle("dark");
  btn.innerText = dark ? "☀ Light" : "☾ Dark";
};
