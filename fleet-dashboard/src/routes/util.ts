// SPDX-License-Identifier: Apache-2.0
import type { NextFunction, Request, Response } from 'express';

/** Forward async errors to the error handler (Express 5 does this itself; this keeps the intent explicit). */
export function asyncRoute(fn: (req: Request, res: Response, next: NextFunction) => Promise<void>) {
  return (req: Request, res: Response, next: NextFunction): void => {
    fn(req, res, next).catch(next);
  };
}
