import { PrismaClient } from "@prisma/client";

export async function listUsers() {
  const prisma = new PrismaClient();
  return prisma.user.findMany();
}
