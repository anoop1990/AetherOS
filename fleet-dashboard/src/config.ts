// SPDX-License-Identifier: Apache-2.0
export interface Config {
  databaseUrl: string;
  signingKeyFile: string;
  host: string;
  port: number;
  webDir: string | undefined;
}

/** Only the database URL, for tools that never sign anything (for example, creating an admin key). */
export function loadDatabaseUrl(env: NodeJS.ProcessEnv): string {
  const databaseUrl = env.FLEET_DATABASE_URL;
  if (!databaseUrl) throw new Error('FLEET_DATABASE_URL is required');
  return databaseUrl;
}

export function loadConfig(env: NodeJS.ProcessEnv): Config {
  const databaseUrl = loadDatabaseUrl(env);
  const signingKeyFile = env.FLEET_SIGNING_KEY_FILE;
  if (!signingKeyFile) throw new Error('FLEET_SIGNING_KEY_FILE is required');
  const port = Number(env.FLEET_PORT ?? '8080');
  if (!Number.isInteger(port) || port < 1 || port > 65535) throw new Error('FLEET_PORT must be a port number');
  return {
    databaseUrl,
    signingKeyFile,
    host: env.FLEET_HOST ?? '127.0.0.1',
    port,
    webDir: env.FLEET_WEB_DIR,
  };
}
