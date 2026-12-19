from polar.postgres import AsyncSession as DB


async def create(db: DB):
    tx = db
    await tx.commit()
