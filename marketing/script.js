"use strict";
const examples = [
  ["um sounds good see you in ten minutes", "Sounds good, see you in 10 minutes."],
  ["send the update to the b to b team", "Send the update to the B2B team."],
  ["include my booking link", "Include https://example.com/book-a-time"]
];
document.querySelectorAll("[data-example]").forEach(button => button.addEventListener("click", () => {
  const example = examples[Number(button.dataset.example)];
  document.querySelector("#spoken").textContent = example[0];
  document.querySelector("#formatted").textContent = example[1];
  document.querySelectorAll("[data-example]").forEach(item => item.setAttribute("aria-pressed", String(item === button)));
}));
document.querySelector("#price-button").addEventListener("click", event => {
  event.preventDefault();
  document.querySelector("#purchase-status").hidden = false;
});
document.querySelector("#year").textContent = new Date().getFullYear();
