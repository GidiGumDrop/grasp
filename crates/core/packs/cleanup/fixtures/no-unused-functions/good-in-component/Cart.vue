<script setup lang="ts">
import { useCart } from "./cart";

const cart = useCart();
</script>

<template>{{ cart }}</template>
