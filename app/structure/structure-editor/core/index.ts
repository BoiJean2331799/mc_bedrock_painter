// Shared core for the structure converter and the structure editor.
export * from './nbt.ts';
export * from './blocks.ts';
export * from './mcstructure.ts';
export * from './javastructure.ts';
export { upgradeBedrockState, LATEST_SCHEMA_VERSION } from './upgrade.ts';
export { DATA, type CoreData } from './data.ts';
