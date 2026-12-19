from sqlalchemy import select

from polar.auth.models import AuthSubject
from polar.authz.repository import select_accessible_org_ids
from polar.models.user_organization import UserOrganization


def f(auth_subject: AuthSubject[int]):
    return select(1).where(UserOrganization.user_id == auth_subject.subject.id)
