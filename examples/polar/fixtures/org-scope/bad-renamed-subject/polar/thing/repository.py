from sqlalchemy import select

from polar.auth.models import AuthSubject
from polar.authz.repository import select_accessible_org_ids
from polar.models.user_organization import UserOrganization


def f(caller: AuthSubject[int]):
    return select(1).where(caller.subject.id == UserOrganization.user_id)
